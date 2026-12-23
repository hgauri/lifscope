//! Regions, their statistics, reduced pictures and volumes, and the background workers that make them.
use crate::cover;
use crate::lif::{Lif, Pixel, Series};
use rayon::prelude::*;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};

/// A series of an open file. Equal when it is the same series of the same opened file.
#[derive(Clone)]
pub struct SeriesRef {
    pub file: Arc<Lif>,
    pub idx: usize,
}

impl SeriesRef {
    pub fn get(&self) -> &Arc<Series> {
        &self.file.series[self.idx]
    }
}
impl PartialEq for SeriesRef {
    fn eq(&self, o: &Self) -> bool {
        self.idx == o.idx && Arc::ptr_eq(&self.file, &o.file)
    }
}
impl Eq for SeriesRef {}
impl Hash for SeriesRef {
    fn hash<H: Hasher>(&self, h: &mut H) {
        (Arc::as_ptr(&self.file) as usize, self.idx).hash(h)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub enum Shape {
    Rect,
    Ellipse,
}

/// A region in image pixels: x0, y0 inclusive, x1, y1 exclusive.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub struct Roi {
    pub shape: Shape,
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Roi {
    pub fn from_drag(shape: Shape, a: (f32, f32), b: (f32, f32), size: (usize, usize)) -> Option<Roi> {
        let cx = |v: f32| v.clamp(0.0, size.0 as f32);
        let cy = |v: f32| v.clamp(0.0, size.1 as f32);
        let r = Roi {
            shape,
            x0: cx(a.0.min(b.0)).floor() as i32,
            y0: cy(a.1.min(b.1)).floor() as i32,
            x1: cx(a.0.max(b.0)).ceil() as i32,
            y1: cy(a.1.max(b.1)).ceil() as i32,
        };
        (r.x1 - r.x0 >= 2 && r.y1 - r.y0 >= 2).then_some(r)
    }

    /// The region moved by whole pixels, kept inside the image.
    pub fn moved(self, dx: i32, dy: i32, size: (usize, usize)) -> Roi {
        let dx = dx.clamp(-self.x0, (size.0 as i32 - self.x1).max(-self.x0));
        let dy = dy.clamp(-self.y0, (size.1 as i32 - self.y1).max(-self.y0));
        Roi { x0: self.x0 + dx, x1: self.x1 + dx, y0: self.y0 + dy, y1: self.y1 + dy, ..self }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        let (a, b) = ((self.x1 - self.x0) as f32 / 2.0, (self.y1 - self.y0) as f32 / 2.0);
        let (u, v) = ((x - self.x0 as f32 - a) / a, (y - self.y0 as f32 - b) / b);
        match self.shape {
            Shape::Rect => u.abs() <= 1.0 && v.abs() <= 1.0,
            Shape::Ellipse => u * u + v * v <= 1.0,
        }
    }

    /// Columns of row `y` inside the region (pixel centres), clipped to the image.
    fn span(&self, y: usize, w: usize) -> Range<usize> {
        let (x0, x1) = (self.x0 as f64, self.x1 as f64);
        let (a, b) = match self.shape {
            Shape::Rect => (x0, x1),
            Shape::Ellipse => {
                let ry = (self.y1 - self.y0) as f64 / 2.0;
                let v = (y as f64 + 0.5 - self.y0 as f64 - ry) / ry;
                let half = (x1 - x0) / 2.0 * (1.0 - v * v).max(0.0).sqrt();
                let c = (x0 + x1) / 2.0;
                ((c - half - 0.5).ceil(), (c + half - 0.5).floor() + 1.0)
            }
        };
        let a = (a.max(0.0) as usize).min(w);
        a..(b.max(0.0) as usize).clamp(a, w)
    }
}

/// What a region holds. Pixels that were never recorded do not count; damaged ones leave it without a value.
#[derive(Clone, Copy, Debug)]
pub struct Stat {
    pub mean: f64,
    pub sd: f64,
    pub gaps: usize,
    pub damaged: bool,
}

/// Mean and standard deviation of the recorded pixels of a region, by the marks of `cover`.
pub fn stats_of(px: &[u8], kind: Pixel, (w, h): (usize, usize), roi: Option<Roi>, marks: Option<&[u8]>) -> Stat {
    let ((y0, y1), bpp) = (rows(h, roi), kind.bytes());
    let line = |y: usize| roi.map_or(0..w, |r| r.span(y, w));
    let (mut gaps, mut damaged) = (0, false);
    if let Some(m) = marks {
        for y in y0..y1 {
            for v in &m[y * w..][line(y)] {
                gaps += usize::from(*v == cover::GAP);
                damaged |= *v == cover::DAMAGED;
            }
        }
    }
    let nan = f64::NAN;
    if damaged {
        return Stat { mean: nan, sd: nan, gaps, damaged };
    }
    let Some(m) = marks.filter(|_| gaps > 0) else {
        let (mean, sd) = stats(px, kind, (w, h), roi);
        return Stat { mean, sd, gaps, damaged };
    };
    let (mut n, mut s, mut s2) = (0usize, 0f64, 0f64);
    for y in y0..y1 {
        let c = line(y);
        let mut marks = m[y * w..][c.clone()].iter();
        each_value(&px[(y * w + c.start) * bpp..(y * w + c.end) * bpp], kind, 1, |v| {
            if marks.next() == Some(&cover::RECORDED) {
                let v = v as f64;
                (n, s, s2) = (n + 1, s + v, s2 + v * v);
            }
        });
    }
    if n == 0 {
        return Stat { mean: nan, sd: nan, gaps, damaged };
    }
    let mean = s / n as f64;
    Stat { mean, sd: (s2 / n as f64 - mean * mean).max(0.0).sqrt(), gaps, damaged }
}

fn rows(h: usize, roi: Option<Roi>) -> (usize, usize) {
    roi.map_or((0, h), |r| ((r.y0.max(0) as usize).min(h), (r.y1.max(0) as usize).min(h)))
}

/// Mean and standard deviation of one plane inside a region (the whole plane without one).
pub fn stats(px: &[u8], kind: Pixel, (w, h): (usize, usize), roi: Option<Roi>) -> (f64, f64) {
    let (y0, y1) = rows(h, roi);
    let bpp = kind.bytes();
    let (mut n, mut s, mut s2) = (0usize, 0f64, 0f64);
    for y in y0..y1 {
        let c = roi.map_or(0..w, |r| r.span(y, w));
        let row = &px[(y * w + c.start) * bpp..(y * w + c.end) * bpp];
        n += c.len();
        match kind {
            Pixel::U8 => {
                // u32 lanes cannot overflow within 4096 pixels
                for part in row.chunks(4096) {
                    s += part.iter().map(|v| *v as u32).sum::<u32>() as f64;
                    s2 += part.iter().map(|v| *v as u32 * *v as u32).sum::<u32>() as f64;
                }
            }
            Pixel::U16 => {
                let v = || row.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u64);
                s += v().sum::<u64>() as f64;
                s2 += v().map(|v| v * v).sum::<u64>() as f64;
            }
            Pixel::F32 => {
                for b in row.chunks_exact(4) {
                    let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64;
                    s += v;
                    s2 += v * v;
                }
            }
        }
    }
    if n == 0 {
        return (f64::NAN, f64::NAN);
    }
    let mean = s / n as f64;
    (mean, (s2 / n as f64 - mean * mean).max(0.0).sqrt())
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct CurveKey {
    pub series: SeriesRef,
    pub ch: usize,
    pub t: usize,
    pub roi: Option<Roi>,
}

pub struct Curve {
    /// NaN where an image was not recorded there, or is damaged.
    pub mean: Vec<f64>,
    pub sd: Vec<f64>,
    /// What to know about the numbers; mostly empty.
    pub note: String,
}

/// Mean and SD of the region in every plane along the axis.
pub fn curve(key: &CurveKey) -> Curve {
    let s = key.series.get();
    let v: Vec<Stat> = (0..s.planes())
        .into_par_iter()
        .map(|k| {
            let (px, marks) = s.plane_and_marks(&key.series.file.map, key.ch, k, key.t);
            stats_of(&px, s.pixel(key.ch), s.size_px(), key.roi, marks.as_deref())
        })
        .collect();
    let of = |n: usize| if v.len() > 1 { format!("{n} of {} images", v.len()) } else { "the image".into() };
    let damaged = v.iter().filter(|v| v.damaged).count();
    let none = v.iter().filter(|v| !v.damaged && v.gaps > 0 && v.mean.is_nan()).count();
    let part = v.iter().filter(|v| v.gaps > 0 && !v.mean.is_nan()).count();
    let notes = [
        s.less.clone(),
        (damaged > 0).then(|| format!("no value where the file is damaged ({})", of(damaged))),
        (none > 0).then(|| format!("no value where nothing was recorded ({})", of(none))),
        (part > 0).then(|| format!("pixels that were never recorded are left out ({})", of(part))),
    ];
    Curve { mean: v.iter().map(|v| v.mean).collect(), sd: v.iter().map(|v| v.sd).collect(), note: notes.into_iter().flatten().collect::<Vec<_>>().join("; ") }
}

/// One picture for the graphics card.
pub struct Plane {
    pub w: usize,
    pub h: usize,
    pub kind: Pixel,
    pub data: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct PlaneKey {
    pub series: SeriesRef,
    pub ch: usize,
    pub k: usize,
    pub t: usize,
    /// Averaged in blocks of this many pixels.
    pub reduce: usize,
}

pub fn plane(key: &PlaneKey) -> Plane {
    let s = key.series.get();
    let raw = s.plane(&key.series.file.map, key.ch, key.k, key.t);
    let (w, h) = s.size_px();
    let kind = s.pixel(key.ch);
    let f = key.reduce.max(1);
    if f == 1 {
        return Plane { w, h, kind, data: raw.into_owned() };
    }
    let (ow, oh) = ((w / f).max(1), (h / f).max(1));
    let bpp = kind.bytes();
    let mut data = vec![0u8; ow * oh * bpp];
    data.par_chunks_mut(ow * bpp).enumerate().for_each(|(y, out)| {
        let mut acc = vec![0f32; ow];
        for yy in y * f..((y + 1) * f).min(h) {
            let row = &raw[yy * w * bpp..(yy + 1) * w * bpp];
            for (x, a) in acc.iter_mut().enumerate() {
                let part = &row[x * f * bpp..((x + 1) * f).min(w) * bpp];
                *a += match kind {
                    Pixel::U8 => part.iter().map(|v| *v as u32).sum::<u32>() as f32,
                    Pixel::U16 => part.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u32).sum::<u32>() as f32,
                    Pixel::F32 => part.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).sum(),
                };
            }
        }
        let n = (f.min(h) * f.min(w)) as f32;
        for (x, a) in acc.iter().enumerate() {
            let v = a / n;
            match kind {
                Pixel::U8 => out[x] = (v + 0.5) as u8,
                Pixel::U16 => out[2 * x..2 * x + 2].copy_from_slice(&((v + 0.5) as u16).to_le_bytes()),
                Pixel::F32 => out[4 * x..4 * x + 4].copy_from_slice(&v.to_le_bytes()),
            }
        }
    });
    Plane { w: ow, h: oh, kind, data }
}

/// How many pixels hold each count, from 0 to full scale.
pub struct Hist {
    pub bins: Vec<u32>,
    /// Share of the pixels at full scale, where the detector could count no further.
    pub saturated: f32,
}

impl Hist {
    /// Share of the pixels above a count.
    pub fn above(&self, v: f32, full: f32) -> f32 {
        let from = (v / full * (self.bins.len() - 1) as f32) as usize + 1;
        self.bins.iter().skip(from).sum::<u32>() as f32 / self.bins.iter().sum::<u32>().max(1) as f32
    }
}

/// A plane with its histogram, both made off the interface's thread. The counts come from every recorded pixel.
pub fn measured(key: &PlaneKey) -> (Plane, Hist) {
    let p = plane(key);
    let s = key.series.get();
    let full = s.full_scale(key.ch) as f32;
    let n = if p.kind == Pixel::U8 { 256 } else { 4096 };
    let mut bins = vec![0u32; n];
    let (mut top, mut all) = (0u32, 0u32);
    let raw = if key.reduce > 1 { Some(s.plane(&key.series.file.map, key.ch, key.k, key.t)) } else { None };
    each_value(raw.as_deref().unwrap_or(&p.data), p.kind, 1, |v| {
        bins[((v / full * (n - 1) as f32) as usize).min(n - 1)] += 1;
        top += u32::from(v >= full);
        all += 1;
    });
    let saturated = if p.kind == Pixel::F32 { 0.0 } else { top as f32 / all.max(1) as f32 };
    (p, Hist { bins, saturated })
}

fn each_value(px: &[u8], kind: Pixel, step: usize, mut f: impl FnMut(f32)) {
    match kind {
        Pixel::U8 => px.iter().step_by(step).for_each(|v| f(*v as f32)),
        Pixel::U16 => px.chunks_exact(2).step_by(step).for_each(|b| f(u16::from_le_bytes([b[0], b[1]]) as f32)),
        Pixel::F32 => px.chunks_exact(4).step_by(step).for_each(|b| f(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
    }
}

/// A display range that shows the brightest plane well: 0 (or the darkest level of a bright, even field) to the 99.8th percentile.
pub fn auto_range<'a>(planes: impl Iterator<Item = &'a Plane>) -> Option<(f32, f32)> {
    let mut best: Option<(f32, f32)> = None;
    for p in planes {
        let n = p.w * p.h;
        let mut v = Vec::with_capacity(1 << 14);
        each_value(&p.data, p.kind, (n / 16384).max(1), |x| v.push(x));
        if v.is_empty() {
            continue;
        }
        let at = |v: &mut Vec<f32>, q: f64| {
            let i = ((v.len() - 1) as f64 * q) as usize;
            *v.select_nth_unstable_by(i, f32::total_cmp).1
        };
        let (lo, hi) = (at(&mut v, 0.002), at(&mut v, 0.998));
        best = Some(best.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
    }
    best.map(|(lo, hi)| (if lo > 0.35 * hi { lo } else { 0.0 }, if hi > lo { hi } else { lo + 1.0 }))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Combine {
    Mean,
    Sum,
    Max,
    /// Every plane tinted by its own wavelength.
    Colour,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct BandKey {
    pub series: SeriesRef,
    pub ch: usize,
    pub t: usize,
    pub from: usize,
    pub to: usize,
    pub how: Combine,
}

pub enum BandImage {
    Gray(Plane, (f32, f32)),
    Rgb { w: usize, h: usize, data: Vec<u8> },
}

/// The planes `from..=to` combined into one picture.
pub fn band(key: &BandKey) -> BandImage {
    let s = key.series.get();
    let (w, h) = s.size_px();
    let kind = s.pixel(key.ch);
    let xs = s.axis_values();
    let colour = key.how == Combine::Colour;
    let nc = if colour { 3 } else { 1 };
    let mut acc = vec![0f32; w * h * nc];
    for (k, x) in xs.iter().enumerate().take(key.to + 1).skip(key.from) {
        let raw = s.plane(&key.series.file.map, key.ch, k, key.t);
        let tint = crate::math::wl_rgb(*x);
        acc.par_chunks_mut(w * nc).enumerate().for_each(|(y, out)| {
            let mut i = 0;
            each_value(&raw[y * w * kind.bytes()..(y + 1) * w * kind.bytes()], kind, 1, |v| {
                if colour {
                    for c in 0..3 {
                        out[i + c] += v * tint[c];
                    }
                } else if key.how == Combine::Max {
                    out[i] = out[i].max(v);
                } else {
                    out[i] += v;
                }
                i += nc;
            });
        });
    }
    if colour {
        let mut top: Vec<f32> = acc.chunks_exact(3).step_by((w * h / 65536).max(1)).map(|c| c[0].max(c[1]).max(c[2])).collect();
        let i = ((top.len() - 1) as f64 * 0.998) as usize;
        let k = 255.0 / top.select_nth_unstable_by(i, f32::total_cmp).1.max(1e-6);
        return BandImage::Rgb { w, h, data: acc.iter().map(|v| (v * k + 0.5).min(255.0) as u8).collect() };
    }
    if key.how == Combine::Mean {
        let n = (key.to - key.from + 1) as f32;
        acc.iter_mut().for_each(|v| *v /= n);
    }
    let p = Plane { w, h, kind: Pixel::F32, data: bytemuck::cast_slice(&acc).to_vec() };
    let range = auto_range(std::iter::once(&p)).unwrap_or((0.0, 1.0));
    BandImage::Gray(p, range)
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct VolumeKey {
    pub series: SeriesRef,
    pub t: usize,
}

/// Up to four channels interleaved for a 3-D texture.
pub struct Volume {
    pub dims: [usize; 3],
    pub nch: usize,
    pub wide: bool,
    pub data: Vec<u8>,
    /// Voxel size, x y z: in µm, or in pixels where the file states no pixel size.
    pub voxel: [f32; 3],
}

pub const VOLUME_SIDE: usize = 512;

pub fn volume(key: &VolumeKey) -> Volume {
    let s = key.series.get();
    let (w, h) = s.size_px();
    let nz = s.planes();
    let f = w.max(h).div_ceil(VOLUME_SIDE);
    let fz = nz.div_ceil(VOLUME_SIDE);
    let (vw, vh, vz) = ((w / f).max(1), (h / f).max(1), (nz / fz).max(1));
    let used = s.channels.len().min(4);
    let nch = [0, 1, 2, 4, 4][used]; // three-channel texels need padding rows; four are simpler
    let wide = (0..used).any(|c| s.pixel(c) != Pixel::U8);
    let bpp = if wide { 2 } else { 1 };
    let mut data = vec![0u8; vw * vh * vz * nch * bpp];
    data.par_chunks_mut(vw * vh * nch * bpp).enumerate().for_each(|(z, out)| {
        for c in 0..used {
            let full = s.full_scale(c) as f32;
            let kind = s.pixel(c);
            let mut acc = vec![0f32; if fz > 1 { vw * vh } else { 0 }];
            let mut put = |i: usize, v: f32| {
                let at = (i * nch + c) * bpp;
                if wide {
                    out[at..at + 2].copy_from_slice(&((v / full * 65535.0 + 0.5) as u16).to_le_bytes());
                } else {
                    out[at] = (v + 0.5) as u8;
                }
            };
            for k in z * fz..((z + 1) * fz).min(nz) {
                let p = plane(&PlaneKey { series: key.series.clone(), ch: c, k, t: key.t, reduce: f });
                let mut i = 0;
                each_value(&p.data, kind, 1, |v| {
                    if fz > 1 { acc[i] += v / fz as f32 } else { put(i, v) }
                    i += 1;
                });
            }
            acc.iter().enumerate().for_each(|(i, v)| put(i, *v));
        }
    });
    let (px, dz, _) = voxel(s);
    let (px, dz) = (px as f32, dz as f32);
    Volume { dims: [vw, vh, vz], nch, wide, data, voxel: [px * f as f32, px * f as f32, dz * fz as f32] }
}

/// Width and depth of a voxel for drawing, and whether they are true to scale. Without a pixel size or a plane spacing the
/// planes are drawn one pixel apart, which says nothing about the specimen.
fn voxel(s: &Series) -> (f64, f64, bool) {
    match (s.pixel_um(), depth_um(s)) {
        (Some(px), Some(dz)) => (px, dz, true),
        (Some(px), None) => (px, px, false),
        (None, _) => (1.0, 1.0, false),
    }
}

fn depth_um(s: &Series) -> Option<f64> {
    s.axis().and_then(|d| d.step_um())
}

/// What stands at the sides of the box around a stack that is `ext` voxels wide, high and deep: lengths where the file
/// gives them, and otherwise only the numbers of pixels and planes.
pub fn sides(s: &Series, ext: [f64; 3]) -> [String; 3] {
    let ((w, h), um) = (s.size_px(), crate::export::um_text);
    let flat = |name: &str, n: usize, e: f64| s.pixel_um().map_or(format!("{name} {n} px"), |_| format!("{name} {}", um(e)));
    let deep = match (depth_um(s), s.pixel_um()) {
        // drawn to scale, so the length of the box counts
        (Some(_), Some(_)) => format!("z {}", um(ext[2])),
        (Some(dz), None) => format!("z {}", um(dz * s.planes() as f64)),
        (None, _) => format!("z {} planes", s.planes()),
    };
    [flat("x", w, ext[0]), flat("y", h, ext[1]), deep]
}

/// The depth of a stack for its colour bar: how much, and in what.
pub fn depth(s: &Series) -> (f64, &'static str) {
    depth_um(s).map_or((s.planes() as f64, "planes"), |dz| (dz * s.planes() as f64, "µm"))
}

/// Why a stack is not drawn in its true proportions, if it is not.
pub fn unscaled(s: &Series) -> Option<&'static str> {
    match (s.pixel_um(), depth_um(s)) {
        (Some(_), Some(_)) => None,
        (Some(_), None) => Some("Not to scale in z: the file does not state the distance of the planes"),
        (None, Some(_)) => Some("Not to scale: the file does not state the pixel size"),
        (None, None) => Some("Not to scale: the file states neither pixel size nor plane distance"),
    }
}

struct Queue<K> {
    wanted: Vec<K>,
    busy: HashSet<K>,
    stop: bool,
}

/// Makes values on background threads. The window says every frame what it still needs, so work nobody waits for is never started.
pub struct Worker<K, V> {
    queue: Arc<(Mutex<Queue<K>>, Condvar)>,
    done: Receiver<(K, V)>,
}

impl<K: Clone + Eq + Hash + Send + 'static, V: Send + 'static> Worker<K, V> {
    pub fn new(threads: usize, wake: impl Fn() + Clone + Send + 'static, make: impl Fn(&K) -> V + Clone + Send + 'static) -> Self {
        let queue = Arc::new((Mutex::new(Queue::<K> { wanted: vec![], busy: HashSet::new(), stop: false }), Condvar::new()));
        let (tx, done) = channel();
        for _ in 0..threads {
            let (queue, tx, wake, make) = (queue.clone(), tx.clone(), wake.clone(), make.clone());
            std::thread::spawn(move || {
                let (lock, cv) = &*queue;
                loop {
                    let key = {
                        let mut q = lock.lock().unwrap();
                        loop {
                            if q.stop {
                                return;
                            }
                            if let Some(i) = q.wanted.iter().position(|k| !q.busy.contains(k)) {
                                let k = q.wanted.remove(i);
                                q.busy.insert(k.clone());
                                break k;
                            }
                            q = cv.wait(q).unwrap();
                        }
                    };
                    let value = make(&key);
                    if tx.send((key, value)).is_err() {
                        return;
                    }
                    wake();
                }
            });
        }
        Worker { queue, done }
    }

    /// Replace the list of missing values, most urgent first.
    pub fn want(&self, keys: Vec<K>) {
        let mut q = self.queue.0.lock().unwrap();
        q.wanted = keys;
        if !q.wanted.is_empty() {
            self.queue.1.notify_all();
        }
    }

    pub fn take(&self) -> Vec<(K, V)> {
        self.take_up_to(usize::MAX)
    }

    pub fn take_up_to(&self, n: usize) -> Vec<(K, V)> {
        let got: Vec<_> = self.done.try_iter().take(n).collect();
        if !got.is_empty() {
            let mut q = self.queue.0.lock().unwrap();
            got.iter().for_each(|(k, _)| {
                q.busy.remove(k);
            });
        }
        got
    }
}

impl<K, V> Drop for Worker<K, V> {
    fn drop(&mut self) {
        if let Ok(mut q) = self.queue.0.lock() {
            q.stop = true;
        }
        self.queue.1.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The histogram is of the recorded counts, all of them, and measuring it changes nothing.
    #[test]
    fn histogram_counts_every_pixel() {
        let path = std::env::temp_dir().join(format!("lifscope histogram {}.lif", std::process::id()));
        crate::sample::write(&path).unwrap();
        let file = Arc::new(crate::lif::Lif::open(&path).unwrap());
        for idx in 0..file.series.len() {
            let series = SeriesRef { file: file.clone(), idx };
            for ch in 0..file.series[idx].channels.len() {
                let key = PlaneKey { series: series.clone(), ch, k: 0, t: 0, reduce: 1 };
                let (p, h) = measured(&key);
                assert_eq!(p.data, plane(&key).data);
                assert_eq!(h.bins.iter().sum::<u32>() as usize, p.w * p.h);
                let full = file.series[idx].full_scale(ch) as f32;
                let mut top = 0;
                each_value(&p.data, p.kind, 1, |v| top += u32::from(v >= full));
                assert_eq!(h.saturated, top as f32 / (p.w * p.h) as f32);
                assert!(h.above(full, full) == 0.0 && h.above(-1.0, full) <= 1.0);
            }
        }
        drop(file);
        let _ = std::fs::remove_file(&path);
    }
}
