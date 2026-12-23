//! Zeiss .czi files: the directory of blocks, the XML notes, and planes put together from their blocks when they are asked for.
//! The layout follows the ZISRAW description and czifile by Christoph Gohlke, which the results are compared with.
use crate::lif::{Bytes, Channel, Dim, LAMBDA_EM, Lif, Pixel, Series, T, X, Y, Z};
use crate::pictures::{full_of, size_details};
use crate::cover;
use memmap2::Mmap;
use rayon::prelude::*;
use roxmltree::{Document, Node};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Larger images are opened from the reduced copies in the file.
const MOST_PIXELS: f64 = 400e6;
/// Unpacked blocks kept for the next look at them, in bytes.
const KEEP: usize = 256 << 20;
/// No single block is larger than this when unpacked.
const BLOCK: usize = 4 << 30;

fn bytes<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at.checked_add(N)?)?.try_into().ok()
}
fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    bytes(b, at).map(i32::from_le_bytes)
}
/// A count or a position, which cannot be negative.
fn size_at(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(i32_at(b, at)?).ok()
}
fn place_at(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(i64::from_le_bytes(bytes(b, at)?)).ok()
}

/// The numbers of a pixel as the file stores them.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Num {
    U8,
    U16,
    I32,
    F32,
    F64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Format {
    num: Num,
    /// Colour samples per pixel.
    samples: usize,
}

impl Format {
    fn of(code: i32) -> Option<Format> {
        let (num, samples) = match code {
            0 => (Num::U8, 1),
            1 => (Num::U16, 1),
            2 => (Num::F32, 1),
            3 => (Num::U8, 3),
            4 => (Num::U16, 3),
            8 => (Num::F32, 3),
            9 => (Num::U8, 4),
            12 => (Num::I32, 1),
            13 => (Num::F64, 1),
            _ => return None,
        };
        Some(Format { num, samples })
    }
    fn bytes(self) -> usize {
        match self.num {
            Num::U8 => 1,
            Num::U16 => 2,
            Num::I32 | Num::F32 => 4,
            Num::F64 => 8,
        }
    }
    /// The type the viewer works with.
    fn pixel(self) -> Pixel {
        match self.num {
            Num::U8 => Pixel::U8,
            Num::U16 => Pixel::U16,
            _ => Pixel::F32,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Extent {
    name: u8,
    start: i64,
    size: usize,
    stored: usize,
}

/// One line of the file's directory of blocks.
#[derive(Clone, Debug)]
struct Entry {
    at: usize,
    format: i32,
    packing: i32,
    part: i32,
    pyramid: u8,
    dims: Vec<Extent>,
}

impl Entry {
    fn read(b: &[u8], at: usize) -> Option<(Entry, usize)> {
        if b.get(at..at + 2)? != b"DV" {
            return None;
        }
        let n = size_at(b, at + 28).filter(|n| *n <= 64)?;
        let dims = (0..n)
            .map(|i| {
                let d = at + 32 + i * 20;
                let size = size_at(b, d + 8).filter(|s| *s > 0)?;
                Some(Extent { name: *b.get(d)?, start: i32_at(b, d + 4)? as i64, size, stored: size_at(b, d + 16).filter(|s| *s > 0).unwrap_or(size) })
            })
            .collect::<Option<_>>()?;
        Some((Entry { at: place_at(b, at + 6)?, format: i32_at(b, at + 2)?, part: i32_at(b, at + 14)?, packing: i32_at(b, at + 18)?, pyramid: *b.get(at + 22)?, dims }, 32 + n * 20))
    }
    fn dim(&self, name: u8) -> Option<&Extent> {
        self.dims.iter().find(|d| d.name == name)
    }
    fn start(&self, name: u8) -> Option<i64> {
        self.dim(name).map(|d| d.start)
    }
    fn resampled(&self) -> bool {
        self.dims.iter().any(|d| d.size != d.stored)
    }
    /// Where it lies, apart from X and Y.
    fn position(&self) -> Vec<(u8, i64)> {
        let mut v: Vec<_> = self.dims.iter().filter(|d| !matches!(d.name, b'X' | b'Y' | b'M')).map(|d| (d.name, d.start)).collect();
        v.sort_unstable();
        v
    }
}

/// A block of pixels and where it goes in a plane.
#[derive(Clone, Debug)]
struct Block {
    segment: usize,
    format: Format,
    packing: i32,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    /// Size as stored, which can be smaller or larger than the area it covers.
    stored: (usize, usize),
    /// Pixels to the first one of this plane, to the next column and to the next row.
    skip: usize,
    step: (usize, usize),
    /// Pixels in the whole block.
    count: usize,
}

struct Unpacked {
    data: Vec<u8>,
    /// Blue comes first.
    bgr: bool,
    /// Width and height, where the packed image states its own.
    size: Option<(usize, usize)>,
}

enum Raw<'a> {
    Map(&'a [u8]),
    Own(Arc<Unpacked>),
}

impl Raw<'_> {
    fn data(&self) -> &[u8] {
        match self {
            Raw::Map(b) => b,
            Raw::Own(u) => &u.data,
        }
    }
}

#[derive(Default)]
struct Kept {
    blocks: HashMap<usize, (u64, Arc<Unpacked>)>,
    bytes: usize,
    clock: u64,
}

/// The planes of a series and the blocks they are made of.
pub struct Blocks {
    size: (usize, usize),
    /// Channels in the file, depths and times.
    n: [usize; 3],
    planes: Vec<Vec<Block>>,
    /// The channel in the file and the colour sample of every channel here.
    from: Vec<(usize, usize)>,
    kinds: Vec<Pixel>,
    /// The channels of the file that are the bands of a lambda scan.
    bands: Vec<usize>,
    kept: Mutex<Kept>,
    /// What becomes of the numbers of every channel in the file, where they are not kept as they are.
    numbers: Vec<Option<&'static str>>,
    /// What could not be read so far.
    pub trouble: Mutex<Option<String>>,
}

impl std::fmt::Debug for Blocks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} planes of {:?}", self.planes.len(), self.size)
    }
}

impl Blocks {
    fn blocks(&self, ch: usize, band: usize, z: usize, t: usize) -> (&[Block], usize) {
        let (c, sample) = self.from[ch];
        let c = self.bands.get(band).copied().unwrap_or(c);
        (&self.planes[(t * self.n[1] + z) * self.n[0] + c], sample)
    }

    /// The bytes of one pixel, and whether they were recorded. Only the block it lies in is unpacked.
    pub fn pixel(&self, map: &[u8], ch: usize, band: usize, z: usize, t: usize, (x, y): (usize, usize)) -> (Vec<u8>, bool) {
        let (blocks, sample) = self.blocks(ch, band, z, t);
        let kind = self.kinds[ch];
        let mut out = vec![0u8; kind.bytes()];
        for b in blocks.iter().rev().filter(|b| (b.x..b.x + b.w).contains(&x) && (b.y..b.y + b.h).contains(&y)) {
            let Some((raw, mask)) = self.tell(self.read(map, b)) else { continue };
            if paste(b, &raw, mask.as_ref(), sample, kind, Area { x, y, w: 1, h: 1 }, &mut out, None) {
                return (out, true);
            }
        }
        (out, false)
    }

    /// The block is the plane, byte for byte.
    fn whole(&self, b: &Block, kind: Pixel) -> bool {
        b.packing == 0 && b.format.samples == 1 && matches!((b.format.num, kind), (Num::U8, Pixel::U8) | (Num::U16, Pixel::U16) | (Num::F32, Pixel::F32)) && (b.w, b.h) == self.size && b.stored == self.size && b.step == (1, b.w)
    }

    /// One plane. What is missing or cannot be read stays 0, and `trouble` says so.
    pub fn plane<'a>(&self, map: &'a [u8], ch: usize, band: usize, z: usize, t: usize) -> Cow<'a, [u8]> {
        self.lay(map, ch, band, z, t, None)
    }

    /// The same, and which pixels were never recorded or are damaged, unless all of them are there.
    pub fn plane_and_marks<'a>(&self, map: &'a [u8], ch: usize, band: usize, z: usize, t: usize) -> (Cow<'a, [u8]>, Option<Vec<u8>>) {
        let mut marks = None;
        let px = self.lay(map, ch, band, z, t, Some(&mut marks));
        (px, marks)
    }

    fn lay<'a>(&self, map: &'a [u8], ch: usize, band: usize, z: usize, t: usize, mut marks: Option<&mut Option<Vec<u8>>>) -> Cow<'a, [u8]> {
        let (blocks, sample) = self.blocks(ch, band, z, t);
        let (kind, (w, h)) = (self.kinds[ch], self.size);
        let bpp = kind.bytes();
        if let [b] = blocks
            && self.whole(b, kind)
            && let Some((Raw::Map(px), None)) = self.tell(self.read(map, b)) {
                return Cow::Borrowed(&px[b.skip * bpp..(b.skip + w * h) * bpp]);
            }
        let mut out = vec![0u8; w * h * bpp];
        let parts: Vec<cover::Rect> = if marks.is_some() { blocks.iter().map(|b| [b.x, b.y, b.w, b.h]).collect() } else { vec![] };
        if let Some(m) = marks.as_deref_mut().filter(|_| !cover::full(&parts, (w, h))) {
            *m = Some(vec![cover::GAP; w * h]);
        }
        for (n, part) in blocks.chunks(64).enumerate() {
            // unpacked side by side, but laid down in order: later tiles lie on top
            let ready: Vec<_> = part.par_iter().map(|b| self.read(map, b)).collect();
            for (i, (b, r)) in part.iter().zip(ready).enumerate() {
                let r = self.tell(r);
                // a block that is not all there needs marks even where the blocks leave nothing open
                let whole = r.as_ref().is_some_and(|(raw, mask)| mask.is_none() && !matches!(raw, Raw::Own(u) if u.size.is_some_and(|s| s != b.stored)));
                if let Some(m) = marks.as_deref_mut().filter(|m| !whole && m.is_none()) {
                    let mut v = vec![cover::GAP; w * h];
                    parts[..n * 64 + i].iter().for_each(|p| cover::paint(&mut v, (w, h), *p, cover::RECORDED));
                    *m = Some(v);
                }
                let mark = marks.as_deref_mut().and_then(|m| m.as_deref_mut());
                match (r, mark) {
                    (Some((raw, mask)), mark) => drop(paste(b, &raw, mask.as_ref(), sample, kind, Area { x: 0, y: 0, w, h }, &mut out, mark)),
                    (None, Some(m)) => cover::paint(m, (w, h), [b.x, b.y, b.w, b.h], cover::DAMAGED),
                    (None, None) => {}
                }
            }
        }
        Cow::Owned(out)
    }

    fn tell<V>(&self, r: Result<V, String>) -> Option<V> {
        r.map_err(|e| {
            self.trouble.lock().unwrap().get_or_insert(e);
        })
        .ok()
    }

    fn read<'a>(&self, map: &'a [u8], b: &Block) -> Result<(Raw<'a>, Option<Mask<'a>>), String> {
        let cut = || "A block of pixels is damaged or cut off, so part of the image is missing".to_string();
        let (data, extra) = segment(map, b.segment).ok_or_else(cut)?;
        let mask = Mask::read(extra);
        let need = b.count * b.format.samples * b.format.bytes();
        if b.packing == 0 || b.packing >= 1000 {
            return data.get(..need).map(|d| (Raw::Map(d), mask)).ok_or_else(cut);
        }
        {
            let mut k = self.kept.lock().unwrap();
            k.clock += 1;
            let now = k.clock;
            if let Some((used, u)) = k.blocks.get_mut(&b.segment) {
                *used = now;
                return Ok((Raw::Own(u.clone()), mask));
            }
        }
        // ZEN stores a block as it is where packing would not make it smaller
        let u = if data.len() == need { Unpacked { data: data.to_vec(), bgr: true, size: None } } else { unpack(data, b, need)? };
        let fits = match u.size {
            // some writers state one row or column more than they packed
            Some((w, h)) => w <= b.stored.0 && h <= b.stored.1 && b.count == b.stored.0 * b.stored.1 && u.data.len() >= w * h * b.format.samples * b.format.bytes(),
            None => u.data.len() >= need,
        };
        if !fits {
            return Err(cut());
        }
        let u = Arc::new(u);
        let mut k = self.kept.lock().unwrap();
        let now = k.clock;
        if u.data.len() <= KEEP / 4 && k.blocks.insert(b.segment, (now, u.clone())).is_none() {
            k.bytes += u.data.len();
            while k.bytes > KEEP {
                let Some(old) = k.blocks.iter().min_by_key(|b| b.1.0).map(|b| *b.0) else { break };
                k.bytes -= k.blocks.remove(&old).map_or(0, |b| b.1.data.len());
            }
        }
        Ok((Raw::Own(u), mask))
    }
}

/// The pixels of a block segment and what is attached to them.
fn segment(map: &[u8], at: usize) -> Option<(&[u8], &[u8])> {
    if !map.get(at..)?.starts_with(b"ZISRAWSUBBLOCK") {
        return None;
    }
    let at = at.checked_add(32)?;
    let (notes, extra, data) = (size_at(map, at)?, size_at(map, at + 4)?, place_at(map, at + 8)?);
    let from = (at + 16).checked_add((32 + size_at(map, at + 44)?.checked_mul(20)?).max(240))?.checked_add(notes)?;
    let to = from.checked_add(data)?;
    Some((map.get(from..to)?, map.get(to..to.checked_add(extra)?).unwrap_or(&[])))
}

/// Which pixels of a block were recorded, one bit each.
struct Mask<'a> {
    w: usize,
    h: usize,
    stride: usize,
    bits: &'a [u8],
}

impl Mask<'_> {
    fn read(extra: &[u8]) -> Option<Mask<'_>> {
        const ID: [u8; 16] = *b"\x67\xea\xe3\xcb\xfc\x5b\x2b\x49\xa1\x6a\xec\xe3\x78\x03\x14\x48";
        let b = if extra.starts_with(&ID) { extra.get(20..)? } else { extra.get(16..)?.strip_prefix(&ID)? };
        let (w, h, kind, stride) = (size_at(b, 0)?, size_at(b, 4)?, i32_at(b, 8)?, size_at(b, 12)?);
        let bits = b.get(16..)?;
        (kind == 0 && stride * 8 >= w && bits.len() >= stride.checked_mul(h)?).then_some(Mask { w, h, stride, bits })
    }
    fn has(&self, x: usize, y: usize) -> bool {
        x < self.w && y < self.h && self.bits[y * self.stride + x / 8] >> (7 - x % 8) & 1 == 1
    }
}

fn unpack(data: &[u8], b: &Block, need: usize) -> Result<Unpacked, String> {
    let bad = |e: &dyn std::fmt::Display| format!("A block of pixels cannot be unpacked, so part of the image is missing: {e}");
    if need > BLOCK {
        return Err(bad(&"it is too large"));
    }
    let zstd = |data: &[u8]| -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(need);
        ruzstd::decoding::StreamingDecoder::new(data).map_err(|e| bad(&e))?.take(need as u64).read_to_end(&mut out).map_err(|e| bad(&e))?;
        Ok(out)
    };
    let plain = |data| Unpacked { data, bgr: true, size: None };
    match b.packing {
        1 => {
            let im = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg).map_err(|e| bad(&e))?;
            if im.color().channel_count() as usize != b.format.samples || b.format.num != Num::U8 {
                return Err(bad(&"its JPEG image is of another type than the file says"));
            }
            Ok(Unpacked { size: Some((im.width() as usize, im.height() as usize)), data: im.into_bytes(), bgr: false })
        }
        2 => {
            let mut out = Vec::with_capacity(need);
            weezl::decode::Decoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8).into_vec(&mut out).decode_all(data).status.map_err(|e| bad(&e))?;
            Ok(plain(out))
        }
        4 => {
            let im = openreadout_jpegxr::decode(data, need.max(1 << 20) * 2).map_err(|e| bad(&e))?;
            use openreadout_jpegxr::SampleType::{F32, U8, U16};
            if im.channels as usize != b.format.samples || !matches!((im.sample, b.format.num), (U8, Num::U8) | (U16, Num::U16) | (F32, Num::F32)) {
                return Err(bad(&"its JPEG XR image is of another type than the file says"));
            }
            Ok(Unpacked { data: im.data, bgr: im.bgr, size: Some((im.width as usize, im.height as usize)) })
        }
        5 => Ok(plain(zstd(data)?)),
        6 => {
            // a short header may say that the low bytes of all numbers come first, then the high bytes
            let split = match data {
                [1, ..] => false,
                [3, 1, how, ..] => how & 1 == 1,
                _ => return Err(bad(&"its header is not known")),
            };
            let v = zstd(&data[data[0] as usize..])?;
            if !split {
                return Ok(plain(v));
            }
            if b.format.num != Num::U16 {
                return Err(bad(&"its bytes are arranged in a way that is not known"));
            }
            let (low, high) = v.split_at(v.len() / 2);
            Ok(plain(low.iter().zip(high).flat_map(|(l, h)| [*l, *h]).collect()))
        }
        _ => Err(bad(&"its packing is not known")),
    }
}

/// Why blocks of this kind cannot be read, if they cannot.
fn unreadable(e: &Entry) -> Option<String> {
    if Format::of(e.format).is_none() {
        return Some("Its pixels are complex numbers or of a type that is not known, which cannot be shown".into());
    }
    let name = match e.packing {
        0 | 1 | 2 | 4 | 5 | 6 | 1000.. => return None,
        3 => "lossless JPEG",
        7 => "the experimental chunked format",
        100..1000 => "a camera's own format",
        _ => "a format that is not known",
    };
    Some(format!("Its images are packed as {name}, which cannot be read. Saved again from ZEN without compression or with Zstd, it can be opened"))
}

/// The viewer works with 8 and 16 bits and 32-bit floating point.
fn converted(n: Num) -> Option<&'static str> {
    match n {
        Num::I32 => Some(crate::pictures::FROM_WHOLE),
        Num::F64 => Some(crate::pictures::FROM_DOUBLE),
        _ => None,
    }
}

/// The part of a plane that is being put together.
#[derive(Clone, Copy)]
struct Area {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

/// Copies one colour sample of a block to its place in an area, and marks the pixels as recorded. False if the block had nothing for it.
#[allow(clippy::too_many_arguments)]
fn paste(b: &Block, raw: &Raw, mask: Option<&Mask>, sample: usize, kind: Pixel, area: Area, out: &mut [u8], mut marks: Option<&mut [u8]>) -> bool {
    let data = raw.data();
    let (n, size, bpp) = (b.format.samples, b.format.bytes(), kind.bytes());
    let (bgr, own) = match raw {
        Raw::Map(_) => (true, None),
        Raw::Own(u) => (u.bgr, u.size),
    };
    let sample = if n > 1 && bgr { 2 - sample } else { sample };
    let (sw, sh) = own.unwrap_or(b.stored);
    let row = if own.is_some() { sw } else { b.step.1 };
    let same = b.stored == (b.w, b.h);
    let plain = matches!((b.format.num, kind), (Num::U8, Pixel::U8) | (Num::U16, Pixel::U16) | (Num::F32, Pixel::F32));
    let (cols, rows) = if same { (b.w.min(sw), b.h.min(sh)) } else { (b.w, b.h) };
    // what the block and the area share, in pixels of the block
    let (from, to) = (area.x.saturating_sub(b.x), (area.x + area.w).saturating_sub(b.x).min(cols));
    let (top, end) = (area.y.saturating_sub(b.y), (area.y + area.h).saturating_sub(b.y).min(rows));
    let mut any = false;
    if from >= to {
        return any;
    }
    for y in top..end {
        let sy = if same { y } else { y * sh / b.h };
        let line = b.skip + sy * row;
        let at = (b.y + y - area.y) * area.w + b.x + from - area.x;
        let mut line_marks = marks.as_deref_mut().map(|m| &mut m[at..at + to - from]);
        let to = &mut out[at * bpp..][..(to - from) * bpp];
        if plain && same && n == 1 && b.step.0 == 1 && mask.is_none() {
            to.copy_from_slice(&data[(line + from) * bpp..][..to.len()]);
            if let Some(m) = line_marks {
                m.fill(cover::RECORDED);
            }
            any = true;
            continue;
        }
        for (x, o) in (from..).zip(to.chunks_exact_mut(bpp)) {
            let sx = if same { x } else { x * sw / b.w };
            if mask.is_some_and(|m| !m.has(sx, sy)) {
                continue;
            }
            any = true;
            if let Some(m) = &mut line_marks {
                m[x - from] = cover::RECORDED;
            }
            let v = &data[((line + sx * b.step.0) * n + sample) * size..][..size];
            match b.format.num {
                Num::I32 => o.copy_from_slice(&(i32::from_le_bytes(v.try_into().unwrap()) as f32).to_le_bytes()),
                Num::F64 => o.copy_from_slice(&(f64::from_le_bytes(v.try_into().unwrap()) as f32).to_le_bytes()),
                _ if plain => o.copy_from_slice(v),
                // channels whose blocks differ in type are kept in the wider one
                Num::U8 if kind == Pixel::U16 => o.copy_from_slice(&(v[0] as u16).to_le_bytes()),
                Num::U8 => o.copy_from_slice(&(v[0] as f32).to_le_bytes()),
                Num::U16 => o.copy_from_slice(&(u16::from_le_bytes([v[0], v[1]]) as f32).to_le_bytes()),
                Num::F32 => {}
            }
        }
    }
    any
}

/// The directory of blocks, or the blocks themselves where the file was closed without one.
fn directory(map: &[u8], at: usize) -> Vec<Entry> {
    if at > 0 && map.get(at..).is_some_and(|b| b.starts_with(b"ZISRAWDIRECTORY")) {
        let mut next = at + 32 + 128;
        return (0..size_at(map, at + 32).unwrap_or(0))
            .map_while(|_| {
                let (e, long) = Entry::read(map, next)?;
                next += long;
                Some(e)
            })
            .collect();
    }
    let (mut out, mut at) = (vec![], 0usize);
    while let Some(long) = map.get(at..at + 32).filter(|h| h.starts_with(b"ZISRAW")).and_then(|h| place_at(h, 16)) {
        if map[at..].starts_with(b"ZISRAWSUBBLOCK")
            && let Some((e, _)) = Entry::read(map, at + 48) {
                out.push(Entry { at, ..e });
            }
        at = match at.checked_add(32).and_then(|a| a.checked_add(long)) {
            Some(next) if next <= map.len() => next,
            _ => break,
        };
    }
    out
}

/// The blocks in full resolution, in the order they are laid down.
fn full_resolution(all: &[Entry]) -> Vec<Entry> {
    let mut v: Vec<Entry> = all.iter().filter(|e| e.pyramid == 0).cloned().collect();
    // some writers do not mark the reduced copies as such
    let full: BTreeSet<_> = v.iter().filter(|e| !e.resampled()).map(Entry::position).collect();
    if !full.is_empty() && v.iter().filter(|e| e.resampled()).all(|e| full.contains(&e.position())) {
        v.retain(|e| !e.resampled());
    }
    v.sort_by_key(|e| e.start(b'M').unwrap_or(-1));
    v
}

fn child<'a, 'i>(n: Node<'a, 'i>, path: &str) -> Option<Node<'a, 'i>> {
    path.split('/').try_fold(n, |n, tag| n.children().find(|c| c.has_tag_name(tag)))
}
fn text(n: Node, path: &str) -> Option<String> {
    child(n, path)?.text().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}
fn number(n: Node, path: &str) -> Option<f64> {
    text(n, path)?.parse().ok().filter(|v: &f64| v.is_finite())
}

#[derive(Clone, Debug, Default)]
struct Dye {
    name: Option<String>,
    colour: Option<[f64; 3]>,
    window: Option<(f64, f64)>,
    laser: Option<f64>,
    bits: Option<u32>,
    facts: Vec<String>,
}

/// What the XML notes say.
#[derive(Default, Debug)]
struct Notes {
    /// Meters from one sample to the next.
    x: Option<f64>,
    z: Option<f64>,
    /// Seconds between two frames as planned, and as listed.
    dt: Option<f64>,
    offsets: Vec<f64>,
    /// When it started, in days since the end of 1899.
    day: Option<f64>,
    channels: Vec<Dye>,
    scenes: HashMap<i64, String>,
    facts: Vec<(String, String)>,
}

/// Days from 1899-12-30 to a date such as 2022-03-22T13:37:33.
fn days(date: &str) -> Option<f64> {
    let n = |r: std::ops::Range<usize>| date.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let day = y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d - 1;
    Some((day - 693_899) as f64 + (n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?) as f64 / 86400.0)
}

fn range(t: &str) -> Option<(f64, f64)> {
    let (a, b) = t.trim().rsplit_once('-')?;
    let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
    (a > 0.0 && b > a).then_some((a, b))
}

/// #AARRGGBB or #RRGGBB.
fn colour(t: &str) -> Option<[f64; 3]> {
    let v = u32::from_str_radix(t.trim().strip_prefix('#')?, 16).ok()?;
    Some([v >> 16 & 255, v >> 8 & 255, v & 255].map(f64::from)).filter(|c| *c != [0.0; 3])
}

impl Notes {
    fn read(xml: &str) -> Option<Notes> {
        let doc = Document::parse(xml.trim_start_matches('\u{feff}').trim_end_matches('\0')).ok()?;
        let root = child(doc.root(), "ImageDocument/Metadata")?;
        let mut n = Notes::default();
        for d in child(root, "Scaling/Items").into_iter().flat_map(|s| s.children()).filter(|d| d.has_tag_name("Distance")) {
            // files without a calibration say 1 m
            let v = number(d, "Value").filter(|v| *v > 0.0 && *v < 1e-2);
            match d.attribute("Id") {
                Some("X") => n.x = v,
                Some("Z") => n.z = v,
                _ => {}
            }
        }
        let info = child(root, "Information");
        let image = child(root, "Information/Image");
        let dims = child(root, "Information/Image/Dimensions");
        n.day = image.and_then(|i| days(&text(i, "AcquisitionDateAndTime")?));
        if let Some(t) = dims.and_then(|d| child(d, "T/Positions")) {
            n.offsets = text(t, "List/Offsets").map(|v| v.split_whitespace().map_while(|v| v.parse().ok()).collect()).unwrap_or_default();
            n.dt = number(t, "Interval/Increment").filter(|v| *v > 0.0);
        }
        if let Some(t) = root.descendants().find(|n| n.has_tag_name("TimeSpan") && n.parent().is_some_and(|p| p.has_tag_name("Interval"))) {
            let ms = text(t, "DefaultUnitFormat").is_some_and(|u| u.eq_ignore_ascii_case("ms"));
            n.dt = n.dt.or(number(t, "Value").filter(|v| *v > 0.0).map(|v| if ms { v / 1000.0 } else { v }));
        }
        for (i, s) in dims.and_then(|d| child(d, "S/Scenes")).into_iter().flat_map(|s| s.children()).filter(|s| s.has_tag_name("Scene")).enumerate() {
            let well = text(s, "ArrayName").or_else(|| child(s, "Shape")?.attribute("Name").map(Into::into));
            let own = s.attribute("Name").map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
            let name = match (well, own) {
                (Some(w), Some(o)) if w != o => format!("{w}, {o}"),
                (Some(a), _) | (None, Some(a)) => a,
                _ => continue,
            };
            n.scenes.insert(s.attribute("Index").and_then(|v| v.parse().ok()).unwrap_or(i as i64), name);
        }
        n.channels(root, dims);
        let mut fact = |k: &str, v: Option<String>| n.facts.extend(v.map(|v| (k.to_string(), v)));
        let lens = child(root, "Information/Instrument/Objectives/Objective");
        fact("Objective", lens.and_then(|o| o.attribute("Name").map(Into::into).or_else(|| text(o, "Manufacturer/Model"))));
        fact("Microscope", child(root, "Information/Instrument/Microscopes/Microscope").and_then(|m| m.attribute("Name").map(Into::into).or_else(|| text(m, "System"))));
        fact("Recorded", image.and_then(|i| text(i, "AcquisitionDateAndTime")).and_then(|d| Some(d.get(..16)?.replace('T', " ") + if d.ends_with('Z') { " UTC" } else { "" })).filter(|d| !d.starts_with("0001")));
        fact("Program", info.and_then(|i| Some(format!("{} {}", text(i, "Application/Name")?, text(i, "Application/Version").unwrap_or_default()).trim().to_string())));
        Some(n)
    }

    fn channels(&mut self, root: Node, dims: Option<Node>) {
        let list = |n: Option<Node>| -> Vec<_> { n.into_iter().flat_map(|c| c.children()).filter(|c| c.has_tag_name("Channel")).map(|c| c.id()).collect() };
        let shown: Vec<Node> = list(child(root, "DisplaySetting/Channels")).into_iter().filter_map(|i| root.document().get_node(i)).collect();
        let main: Vec<Node> = list(dims.and_then(|d| child(d, "Channels"))).into_iter().filter_map(|i| root.document().get_node(i)).collect();
        let from = if main.is_empty() { &shown } else { &main };
        for (i, c) in from.iter().enumerate() {
            let same = |s: &&Node| s.attribute("Id").is_some() && s.attribute("Id") == c.attribute("Id");
            let look = shown.iter().find(same).or(shown.get(i).filter(|_| shown.len() == from.len()));
            let name = |n: &Node| n.attribute("Name").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).or_else(|| text(*n, "Name"));
            let mut d = Dye {
                name: name(c).or_else(|| name(look?)),
                colour: text(*c, "Color").or_else(|| text(*look?, "Color")).and_then(|t| colour(&t)),
                window: text(*c, "DetectionWavelength/Ranges").and_then(|t| range(&t)),
                laser: number(*c, "LightSourcesSettings/LightSourceSettings/Wavelength").filter(|v| *v > 0.0),
                bits: number(*c, "ComponentBitCount").map(|v| v as u32),
                facts: vec![],
            };
            d.facts.extend(text(*c, "Fluor").or_else(|| text(*look?, "DyeName")).filter(|f| Some(f) != d.name.as_ref()));
            d.facts.extend(number(*c, "EmissionWavelength").filter(|v| *v > 0.0).map(|v| format!("emission {} nm", crate::math::fmt(v))));
            d.facts.extend(d.window.map(|(a, b)| format!("detection {}–{} nm", crate::math::fmt(a), crate::math::fmt(b))));
            d.facts.extend(d.laser.map(|l| format!("laser {} nm", crate::math::fmt(l))));
            // recorded in nanoseconds
            d.facts.extend(number(*c, "ExposureTime").filter(|v| *v > 0.0).map(|v| format!("exposure {} ms", crate::math::fmt(v / 1e6))));
            d.facts.extend(number(*c, "PinholeSizeAiry").filter(|v| *v > 0.0).map(|v| format!("pinhole {} AU", crate::math::fmt(v))));
            self.channels.push(d);
        }
    }
}

/// The XML notes and the time stamps attached to the file.
fn notes(map: &[u8], xml: usize, attached: usize) -> (Option<Notes>, Vec<f64>) {
    let n = (|| {
        map.get(xml..)?.starts_with(b"ZISRAWMETADATA").then_some(())?;
        let from = xml + 32 + 256;
        Notes::read(&String::from_utf8_lossy(map.get(from..from + size_at(map, xml + 32)?)?))
    })();
    let stamps = (|| {
        map.get(attached..)?.starts_with(b"ZISRAWATTDIR").then_some(())?;
        let count = size_at(map, attached + 32)?;
        let entry = (0..count).map(|i| attached + 32 + 256 + i * 128).take_while(|e| *e < map.len()).find(|e| map.get(e + 48..).is_some_and(|b| b.starts_with(b"TimeStamps\0")))?;
        let at = place_at(map, entry + 12)?.checked_add(32 + 256)?;
        (0..size_at(map, at + 4)?).map(|i| bytes(map, at + 8 + i * 8).map(f64::from_le_bytes)).collect::<Option<Vec<f64>>>()
    })();
    (n, stamps.unwrap_or_default())
}

/// Seconds since the first of `frames` frames, from the time stamps of the file.
fn seconds(stamps: &[f64], first: usize, frames: usize, day: Option<f64>) -> Option<Vec<f64>> {
    let v = stamps.get(first..first.checked_add(frames)?)?;
    // seconds since the start or, from other programs, days since 1899
    let unit = if day.is_some_and(|d| d > 1.0 && (v[0] - d).abs() < 2.0) { 86400.0 } else { 1.0 };
    (frames > 1 && v.windows(2).all(|w| w[0] <= w[1]) && v[frames - 1] > v[0]).then(|| v.iter().map(|x| (x - v[0]) * unit).collect())
}

/// The channels that are the bands of a lambda scan in order, where the first starts, the step, and the width of a band if known.
fn lambda(dyes: &[Option<&Dye>]) -> Option<(Vec<usize>, f64, f64, Option<f64>)> {
    let even = |mut v: Vec<(usize, f64)>| {
        v.sort_by(|a, b| a.1.total_cmp(&b.1));
        let n = v.len();
        let step = (v.last()?.1 - v[0].1) / (n.max(2) - 1) as f64;
        (n >= 8 && step > 0.5 && v.iter().enumerate().all(|(i, x)| (x.1 - v[0].1 - step * i as f64).abs() < 1.0)).then(|| (v.iter().map(|x| x.0).collect::<Vec<_>>(), v[0].1, step))
    };
    // neighbouring narrow windows of the spectral detector; a transmission channel next to them has none
    let narrow: Vec<(usize, (f64, f64))> = dyes.iter().enumerate().filter_map(|(i, d)| Some((i, (*d)?.window.filter(|w| w.1 - w.0 <= 40.0)?))).collect();
    if let Some((order, first, step)) = even(narrow.iter().map(|(i, w)| (*i, w.0)).collect()) {
        let wide = narrow.iter().map(|(_, w)| w.1 - w.0).sum::<f64>() / narrow.len() as f64;
        return ((wide - step).abs() < step * 0.25 + 1.0).then_some((order, first, step, Some(wide)));
    }
    // older files only name the channels after their wavelength
    let named: Option<Vec<(usize, f64)>> = dyes.iter().enumerate().map(|(i, d)| Some((i, (*d)?.name.as_ref()?.parse::<f64>().ok().filter(|v| (300.0..1100.0).contains(v))?))).collect();
    even(named?).map(|(order, first, step)| (order, first, step, None))
}

/// The blocks of one series: a scene, seen at one phase, angle or illumination.
struct Part<'a> {
    scene: Option<i64>,
    /// Dimensions the viewer has no control for, with their place.
    rest: Vec<(u8, i64)>,
    pieces: Vec<Piece<'a>>,
}

/// One plane of an entry; most entries hold just one.
#[derive(Clone)]
struct Piece<'a> {
    e: &'a Entry,
    c: i64,
    z: i64,
    t: i64,
    rest: Vec<(u8, i64)>,
    skip: usize,
}

fn pieces(e: &Entry) -> Vec<Piece<'_>> {
    let mut out = vec![Piece { e, c: 0, z: 0, t: 0, rest: vec![], skip: 0 }];
    let mut far = 1usize;
    for d in &e.dims {
        if !matches!(d.name, b'X' | b'Y' | b'M' | b'S') {
            out = out
                .into_iter()
                .flat_map(|p| {
                    (0..d.stored.min(4096)).map(move |i| {
                        let mut p = p.clone();
                        let at = d.start + i as i64;
                        p.skip = p.skip.saturating_add(i.saturating_mul(far));
                        match d.name {
                            b'C' => p.c = at,
                            b'Z' => p.z = at,
                            b'T' => p.t = at,
                            _ => p.rest.push((d.name, at)),
                        }
                        p
                    })
                })
                .collect();
        }
        far = far.saturating_mul(d.stored);
    }
    out.iter_mut().for_each(|p| p.rest.sort_unstable());
    out
}

fn parts<'a>(entries: &'a [Entry], split_z: bool) -> Vec<Part<'a>> {
    let mut scenes: BTreeSet<Option<i64>> = entries.iter().map(|e| e.start(b'S')).collect();
    if scenes.len() > 1 {
        scenes.remove(&None); // blocks without a scene belong to all of them
    }
    let mut out = vec![];
    for scene in scenes {
        let mut by: BTreeMap<Vec<(u8, i64)>, Vec<Piece>> = BTreeMap::new();
        for mut p in entries.iter().filter(|e| e.start(b'S').is_none_or(|s| Some(s) == scene)).flat_map(pieces) {
            if split_z {
                p.rest.push((b'Z', std::mem::take(&mut p.z)));
            }
            by.entry(p.rest.clone()).or_default().push(p);
        }
        // only what differs needs a name
        let keys: Vec<Vec<(u8, i64)>> = by.keys().cloned().collect();
        out.extend(by.into_iter().map(|(k, pieces)| Part { scene, rest: k.into_iter().filter(|d| keys.iter().any(|o| !o.contains(d))).collect(), pieces }));
    }
    out
}

/// The least whole reduction at which a part fits, its pieces there, and the size of the image.
fn reduced<'a>(p: &Part<'a>, copies: &'a [Entry], area: f64, most: f64) -> Option<(f64, Vec<Piece<'a>>)> {
    let mut levels: BTreeMap<usize, Vec<Piece>> = BTreeMap::new();
    let want = &p.pieces[0].rest;
    for e in copies.iter().filter(|e| e.start(b'S').is_none_or(|s| p.scene.is_none_or(|p| p == s))) {
        // the blocks at the edges are rounded, the largest side is the closest
        let f = b"XY".iter().filter_map(|d| e.dim(*d)).max_by_key(|d| d.stored).map_or(1.0, |d| d.size as f64 / d.stored as f64);
        levels.entry(f.round() as usize).or_default().extend(pieces(e).into_iter().filter(|p| p.rest == *want));
    }
    let planes = |v: &[Piece]| v.iter().map(|p| (p.c, p.z, p.t)).collect::<BTreeSet<_>>();
    let all = planes(&p.pieces);
    levels.into_iter().find(|(f, v)| *f > 1 && area / (f * f) as f64 <= most && planes(v) == all).map(|(f, v)| (f as f64, v))
}

struct Source<'a> {
    map: &'a [u8],
    notes: &'a Notes,
    stamps: &'a [f64],
    stem: &'a str,
    copies: &'a [Entry],
    most: f64,
}

fn span(v: impl Iterator<Item = i64> + Clone) -> (i64, usize) {
    let (a, b) = (v.clone().min().unwrap_or(0), v.max().unwrap_or(0));
    (a, (b - a + 1) as usize)
}

impl Source<'_> {
    /// One series, or two where a lambda scan has other channels next to it.
    fn series(&self, p: &Part, name: String) -> Result<Vec<Series>, String> {
        let xy = |e: &Entry, d| e.dim(d).map_or((0, 1, 1), |d| (d.start, d.size, d.stored));
        let edges = |d| {
            let v = p.pieces.iter().map(move |p| xy(p.e, d));
            (v.clone().map(|v| v.0).min().unwrap(), v.map(|v| v.0 + v.1 as i64).max().unwrap())
        };
        let ((x0, x1), (y0, y1)) = (edges(b'X'), edges(b'Y'));
        let area = (x1 - x0) as f64 * (y1 - y0) as f64;
        let (shrink, pieces) = if area <= self.most {
            (1.0, p.pieces.clone())
        } else {
            reduced(p, self.copies, area, self.most).ok_or_else(|| format!("{name} is too large ({} × {} px) and has no reduced copy in the file", x1 - x0, y1 - y0))?
        };
        if let Some(why) = pieces.iter().find_map(|p| unreadable(p.e)) {
            return Err(why);
        }
        let cs: Vec<i64> = pieces.iter().map(|p| p.c).collect::<BTreeSet<_>>().into_iter().collect();
        let ((z0, nz), (t0, nt)) = (span(pieces.iter().map(|p| p.z)), span(pieces.iter().map(|p| p.t)));
        let nc = cs.len();
        let many = nc.checked_mul(nz).and_then(|n| n.checked_mul(nt)).filter(|n| *n <= 10_000_000).ok_or("The directory of blocks is damaged")?;
        let mut planes: Vec<Vec<Block>> = vec![vec![]; many];
        let mut formats: Vec<Option<Format>> = vec![None; nc];
        let mut size = (0, 0);
        for p in &pieces {
            let ((x, w, sw), (y, h, sh)) = (xy(p.e, b'X'), xy(p.e, b'Y'));
            let format = Format::of(p.e.format).unwrap();
            let near = |v: i64| (v as f64 / shrink).round() as usize;
            let mut b = Block { segment: p.e.at, format, packing: p.e.packing, x: near(x - x0), y: near(y - y0), w, h, stored: (sw, sh), skip: p.skip, step: (1, 1), count: 1 };
            if shrink > 1.0 {
                (b.w, b.h) = (sw, sh);
            }
            for d in &p.e.dims {
                match d.name {
                    b'X' => b.step.0 = b.count,
                    b'Y' => b.step.1 = b.count,
                    _ => {}
                }
                b.count = b.count.checked_mul(d.stored).filter(|n| *n <= BLOCK / 32).ok_or("The directory of blocks is damaged")?;
            }
            size = (size.0.max(b.x + b.w), size.1.max(b.y + b.h));
            let c = cs.binary_search(&p.c).unwrap();
            let f = formats[c].get_or_insert(format);
            if f.samples != format.samples {
                return Err("A channel of it is partly gray and partly in colour, which cannot be shown".into());
            }
            if format.pixel().bytes() > f.pixel().bytes() {
                *f = format;
            }
            planes[((p.t - t0) as usize * nz + (p.z - z0) as usize) * nc + c].push(b);
        }
        let dyes: Vec<Option<&Dye>> = cs.iter().map(|c| usize::try_from(*c).ok().and_then(|c| self.notes.channels.get(c))).collect();
        let scan = lambda(&dyes).filter(|_| formats.iter().all(|f| f.is_some_and(|f| f.samples == 1)));
        let missing = planes.iter().filter(|p| p.is_empty()).count();
        let mut sets: Vec<(Vec<usize>, bool)> = vec![];
        if let Some((bands, ..)) = &scan {
            sets.push((bands.clone(), true));
            let others: Vec<usize> = (0..nc).filter(|c| !bands.contains(c)).collect();
            if !others.is_empty() {
                sets.push((others, false));
            }
        } else {
            sets.push(((0..nc).collect(), false));
        }
        let mut out = vec![];
        for (set, spectral) in sets {
            let from: Vec<(usize, usize)> = if spectral { vec![(set[0], 0)] } else { set.iter().flat_map(|c| (0..formats[*c].unwrap().samples.min(3)).map(|s| (*c, s))).collect() };
            let wide = |c: &usize| formats[*c].unwrap().pixel();
            let kinds: Vec<Pixel> = if spectral { vec![set.iter().map(wide).max_by_key(|k| k.bytes()).unwrap()] } else { from.iter().map(|(c, _)| wide(c)).collect() };
            let channels = self.channels(&from, &kinds, &formats, &dyes, spectral);
            let blocks = Blocks { size, n: [nc, nz, nt], planes: planes.clone(), from, kinds, bands: if spectral { set.clone() } else { vec![] }, numbers: formats.iter().map(|f| converted(f.unwrap().num)).collect(), kept: Mutex::default(), trouble: Mutex::default() };
            let mut dims = self.dims(size, shrink, (z0, nz), (t0, nt));
            let stamps = usize::try_from(t0).ok().and_then(|t| seconds(self.stamps, t, nt, self.notes.day).or_else(|| seconds(&self.notes.offsets, t, nt, None)));
            if let (Some(v), Some(d)) = (&stamps, dims.iter_mut().find(|d| d.id == T)) {
                (d.origin, d.length, d.unit) = (0.0, *v.last().unwrap(), "s".into());
            }
            let mut band = None;
            if let Some((_, first, step, width)) = scan.as_ref().filter(|_| spectral) {
                dims.push(Dim { id: LAMBDA_EM, n: set.len(), origin: first * 1e-9, length: step * 1e-9 * (set.len() - 1) as f64, unit: "m".into(), inc: 0 });
                band = *width;
            }
            let name = if scan.is_some() && !spectral { format!("{name}, other channels") } else { name.clone() };
            let lasers: BTreeSet<u64> = set.iter().filter_map(|c| dyes[*c]?.laser).map(|l| (l * 10.0).round() as u64).collect();
            let ex = lasers.iter().map(|l| crate::math::fmt(*l as f64 / 10.0)).collect::<Vec<_>>().join("/");
            let em = if spectral { band.zip(scan.as_ref()).map(|(w, s)| (s.1, s.1 + s.2 * (set.len() - 1) as f64 + w)) } else { dyes[set[0]].and_then(|d| d.window).filter(|_| set.len() == 1) };
            let mut s = Series {
                name: name.clone(),
                path: name,
                dims,
                channels,
                offset: 0,
                size: self.map.len(),
                ex: Some(ex).filter(|e| !e.is_empty()),
                em: em.map(|(a, b)| format!("{}–{}", crate::math::fmt(a), crate::math::fmt(b))),
                band,
                stamps,
                details: vec![],
                mosaic: None,
                starts: None,
                blocks: Some(Arc::new(blocks)),
                less: (shrink > 1.0).then(|| format!("reduced {shrink} times")),
            };
            self.full_scale(&mut s, &set, &dyes, spectral);
            self.describe(&mut s, &set, &dyes, spectral, shrink, missing, planes.iter().map(Vec::len).max().unwrap_or(1));
            out.push(s);
        }
        Ok(out)
    }

    fn dims(&self, (w, h): (usize, usize), shrink: f64, (_, nz): (i64, usize), (_, nt): (i64, usize)) -> Vec<Dim> {
        let space = |id, n: usize| match self.notes.x {
            Some(u) => Dim { id, n, origin: 0.0, length: (n - 1) as f64 * u * shrink, unit: "m".into(), inc: 0 },
            None => Dim { id, n, origin: 0.0, length: (n - 1) as f64, unit: String::new(), inc: 0 },
        };
        // without a step the planes are numbered from 1
        let along = |id, n: usize, step: Option<f64>, unit: &str| match step {
            Some(s) => Dim { id, n, origin: 0.0, length: (n - 1) as f64 * s, unit: unit.into(), inc: 0 },
            None => Dim { id, n, origin: 1.0, length: (n - 1) as f64, unit: String::new(), inc: 0 },
        };
        let mut dims = vec![space(X, w), space(Y, h)];
        if nz > 1 {
            dims.push(along(Z, nz, self.notes.z, "m"));
        }
        if nt > 1 {
            dims.push(along(T, nt, self.notes.dt, "s"));
        }
        dims
    }

    fn channels(&self, from: &[(usize, usize)], kinds: &[Pixel], formats: &[Option<Format>], dyes: &[Option<&Dye>], spectral: bool) -> Vec<Channel> {
        let one = |(i, (c, sample)): (usize, &(usize, usize))| {
            let colours = formats[*c].unwrap().samples > 1;
            let dye = dyes[*c].filter(|_| !spectral);
            let lut = if colours {
                ["Photo red", "Photo green", "Photo blue"][*sample]
            } else if spectral {
                "Gray"
            } else if let Some(c) = dye.and_then(|d| d.colour) {
                crate::tiff::lut_name(c)
            } else if from.len() == 1 {
                "Gray"
            } else {
                ["Green", "Red", "Blue", "Gray", "Cyan", "Magenta", "Yellow"][i % 7]
            };
            let name = dye.and_then(|d| d.name.clone());
            let name = if colours {
                let part = ["red", "green", "blue"][*sample];
                Some(name.map_or(part.into(), |n| format!("{n}, {part}")))
            } else {
                name
            };
            Channel { float: kinds[i] == Pixel::F32, resolution: kinds[i].bytes() as u32 * 8, inc: 0, lut: lut.into(), detector: name, window: dye.and_then(|d| d.window), full: None }
        };
        from.iter().enumerate().map(one).collect()
    }

    /// Cameras with 12 or 14 bits stop below the top of the 16 bits they are stored in.
    fn full_scale(&self, s: &mut Series, set: &[usize], dyes: &[Option<&Dye>], spectral: bool) {
        full_of(s, self.map);
        let top = |s: &Series, ch: usize| {
            let c = if spectral { set[0] } else { s.blocks.as_ref().unwrap().from[ch].0 };
            let bits = dyes[c].and_then(|d| d.bits).filter(|b| (9..16).contains(b) && s.pixel(ch) == Pixel::U16)?;
            Some((1u32 << bits) - 1)
        };
        let tops: Vec<Option<u32>> = (0..s.channels.len()).map(|ch| top(s, ch)).collect();
        // processed images can go beyond it, and then it says nothing about any channel
        let (nk, nt) = (s.planes(), s.times());
        let every = (nk * nt).div_ceil(16);
        let holds = |ch: usize, top: u32| (0..nk * nt).step_by(every).all(|i| s.plane(self.map, ch, i % nk, i / nk).chunks_exact(2).all(|b| u16::from_le_bytes([b[0], b[1]]) as u32 <= top));
        if tops.par_iter().enumerate().all(|(ch, top)| top.is_none_or(|t| holds(ch, t))) {
            s.channels.iter_mut().zip(tops).for_each(|(c, t)| c.full = c.full.or(t.map(f64::from)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn describe(&self, s: &mut Series, set: &[usize], dyes: &[Option<&Dye>], spectral: bool, shrink: f64, missing: usize, tiles: usize) {
        let mut d = size_details(s, "Zeiss CZI");
        if shrink > 1.0 {
            d.push(("Resolution".into(), format!("reduced {shrink} times, because the whole image is too large")));
        }
        if let Some(n) = set.iter().filter_map(|c| s.blocks.as_ref()?.numbers[*c]).next() {
            d.push(("Numbers".into(), n.into()));
        }
        if tiles > 1 {
            d.push(("Mosaic".into(), format!("{tiles} tiles")));
        }
        if missing > 0 {
            d.push(("Not recorded".into(), format!("{missing} of the images, shown black")));
        }
        if spectral {
            let v = s.axis_values();
            d.push(("Emission".into(), format!("{} bands, {:.0}–{:.0} nm", v.len(), v[0], v[v.len() - 1])));
        }
        d.extend(self.notes.facts.iter().cloned());
        for (i, c) in set.iter().enumerate().take(if spectral { 0 } else { 12 }) {
            if let Some(dye) = dyes[*c].filter(|d| !d.facts.is_empty()) {
                d.push((dye.name.clone().unwrap_or(format!("Channel {}", i + 1)), dye.facts.join(", ")));
            }
        }
        s.details = d;
    }
}

/// The name of a dimension the viewer has no control for.
fn rest_name(d: u8) -> &'static str {
    match d {
        b'H' => "phase",
        b'R' => "rotation",
        b'I' => "illumination",
        b'B' => "block",
        b'V' => "view",
        b'Z' => "plane",
        _ => "part",
    }
}

pub fn is_czi(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("czi"))
}

pub fn open(path: &Path) -> Result<Lif, String> {
    open_within(path, MOST_PIXELS)
}

/// Opens a file; images with more pixels than `most` come from their reduced copies.
pub fn open_within(path: &Path, most: f64) -> Result<Lif, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Cannot open the file: {e}"))?;
    // SAFETY: the file is only read, as with .lif files.
    let map = unsafe { Mmap::map(&file) }.map_err(|e| format!("Cannot read the file: {e}"))?;
    if !map.starts_with(b"ZISRAWFILE\0") {
        return Err("This is not a Zeiss .czi file".into());
    }
    let head = |at: usize| place_at(&map, 32 + at);
    let (Some(dir), Some(xml), Some(attached)) = (head(52), head(60), head(72)) else { return Err("The file ends too early; it may be cut off".into()) };
    let part = i32_at(&map, 32 + 48).unwrap_or(0);
    let mut all = directory(&map, dir);
    if all.is_empty() {
        return Err("The file holds no images".into());
    }
    let listed = all.len();
    all.retain(|e| e.part == 0 || e.part == part);
    if all.is_empty() {
        return Err("Its images are in the other files of a set (such as name (1).czi), which cannot be read together yet. Open those files instead".into());
    }
    let elsewhere = listed - all.len();
    let (notes, stamps) = notes(&map, xml, attached);
    let unread = notes.is_none();
    let notes = notes.unwrap_or_default();
    let full = full_resolution(&all);
    let (full, copies) = if full.is_empty() { (all, vec![]) } else { (full, all.into_iter().filter(|e| e.pyramid != 0 || e.resampled()).collect()) };
    // the planes of a spectral z-stack become series of their own: a lambda scan is browsed by wavelength
    let cs: BTreeSet<i64> = full.iter().flat_map(pieces).map(|p| p.c).collect();
    let dyes: Vec<Option<&Dye>> = cs.iter().map(|c| usize::try_from(*c).ok().and_then(|c| notes.channels.get(c))).collect();
    let parts = parts(&full, lambda(&dyes).is_some());
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let source = Source { map: &map, notes: &notes, stamps: &stamps, stem: &stem, copies: &copies, most };
    let scenes: BTreeSet<_> = parts.iter().map(|p| p.scene).collect();
    let mut names: Vec<String> = parts.iter().map(|p| source.name(p, scenes.len() > 1)).collect();
    for i in 0..names.len() {
        if names.iter().skip(i + 1).any(|n| *n == names[i]) {
            // several fields of a well can have the same name
            let same = names[i].clone();
            names.iter_mut().filter(|n| **n == same).enumerate().for_each(|(k, n)| *n = format!("{same} ({})", k + 1));
        }
    }
    let read: Vec<Result<Vec<Series>, String>> = parts.par_iter().zip(names).map(|(p, name)| source.series(p, name)).collect();
    let mut trouble: Vec<String> = vec![];
    let mut series: Vec<Arc<Series>> = vec![];
    for r in read {
        match r {
            Ok(v) => series.extend(v.into_iter().map(Arc::new)),
            Err(e) => trouble.push(e),
        }
    }
    if series.is_empty() {
        return Err(trouble.swap_remove(0));
    }
    if let Some(first) = trouble.first() {
        trouble = vec![format!("{} of its images could not be opened. {first}", trouble.len())];
    }
    if elsewhere > 0 {
        trouble.push("Part of its images are in the other files of a set, which cannot be read together yet".into());
    }
    if unread {
        trouble.push("Its notes are missing or damaged, so it has no pixel size, times or channel names".into());
    }
    Ok(Lif { path: path.into(), series, map: Bytes::Map(map), picture: true, warnings: trouble, originals: crate::keep::Originals::new(&[path]) })
}

impl Source<'_> {
    fn name(&self, p: &Part, many: bool) -> String {
        let scene = p.scene.map(|s| self.notes.scenes.get(&s).cloned().unwrap_or(format!("Scene {}", s + 1)));
        let mut name = scene.filter(|_| many).unwrap_or(self.stem.to_string());
        for (d, at) in &p.rest {
            name += &format!(", {} {}", rest_name(*d), at + 1);
        }
        // a slash would make a folder of it
        name.replace('/', "-")
    }
}
