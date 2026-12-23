//! A small made-up .lif with one series of every kind, for trying the program and for the tests.
use crate::math::ticks;
use std::io::Write;
use std::path::Path;

const UM: f64 = 0.5e-6;

/// xorshift: the same pictures every time, without a dependency.
struct Rng(u64);
impl Rng {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.unit()
    }
    fn noise(&mut self, sd: f64) -> f64 {
        ((0..6).map(|_| self.unit()).sum::<f64>() - 3.0) * sd * 1.41
    }
}

fn dye(nm: f64, peak: f64, width: f64) -> f64 {
    let w = if nm < peak { width * 0.7 } else { width * 1.4 };
    (-0.5 * ((nm - peak) / w).powi(2)).exp()
}

const DYES: [(f64, f64); 2] = [(445.0, 22.0), (555.0, 26.0)];

fn beads(rng: &mut Rng, n: usize, size: f64, r: (f64, f64)) -> Vec<(f64, f64, f64)> {
    let mut out: Vec<(f64, f64, f64)> = vec![];
    while out.len() < n {
        let (x, y, r) = (rng.range(14.0, size - 14.0), rng.range(14.0, size - 14.0), rng.range(r.0, r.1));
        if out.iter().all(|b| (b.0 - x).hypot(b.1 - y) > b.2 + r + 3.0) {
            out.push((x, y, r));
        }
    }
    out
}

fn disc(d: f64, r: f64) -> f64 {
    ((r - d) / 1.2 + 0.5).clamp(0.0, 1.0) * (0.75 + 0.25 * (1.0 - (d / r).powi(2)).max(0.0).sqrt())
}

struct Entry {
    name: &'static str,
    data: Vec<u8>,
    channels: String,
    dims: String,
    extra: String,
}

fn dim(id: i32, n: usize, origin: f64, length: f64, unit: &str, inc: usize) -> String {
    format!(r#"<DimensionDescription DimID="{id}" NumberOfElements="{n}" Origin="{origin:e}" Length="{length:e}" Unit="{unit}" BitInc="0" BytesInc="{inc}"/>"#)
}

fn xy(n: usize, bpp: usize) -> String {
    let len = (n - 1) as f64 * UM;
    dim(1, n, 0.0, len, "m", bpp) + &dim(2, n, 0.0, len, "m", bpp * n)
}

fn channel(bits: u32, inc: usize, lut: &str) -> String {
    format!(r#"<ChannelDescription DataType="0" ChannelTag="0" Resolution="{bits}" LUTName="{lut}" BytesInc="{inc}" BitInc="0"/>"#)
}

fn hardware(det: &[(&str, f64, f64)], laser: u32) -> String {
    let d: String = det.iter().enumerate().map(|(i, d)| format!(r#"<Detector Name="{}" Channel="{}" Gain="120" IsActive="1"/>"#, d.0, i + 1)).collect();
    let b: String = det.iter().enumerate().filter(|(_, d)| d.2 > 0.0).map(|(i, d)| format!(r#"<MultiBand Channel="{}" LeftWorld="{}" RightWorld="{}"/>"#, i + 1, d.1, d.2)).collect();
    format!(
        r#"<Attachment Name="HardwareSetting"><ATLConfocalSettingDefinition ObjectiveName="HC PL APO 20x/0.75 CS2" Zoom="2" PinholeAiry="1" ScanSpeed="400"/><DetectorList>{d}</DetectorList><Spectro>{b}</Spectro><AotfList><LaserLineSetting LaserLine="{laser}" IntensityDev="4"/></AotfList></Attachment>"#
    )
}

fn entries() -> Vec<Entry> {
    let mut rng = Rng(0x9E3779B97F4A7C15);
    let mut out = vec![];
    // lambda scan: beads of two dyes, 410–700 nm
    let n = 256usize;
    let bs = beads(&mut rng, 22, n as f64, (8.0, 17.0));
    let mut shape = vec![[0f64; 2]; n * n];
    for (i, b) in bs.iter().enumerate() {
        let k = rng.range(0.7, 1.0);
        for (p, s) in shape.iter_mut().enumerate() {
            s[i % 2] += k * disc(((p % n) as f64 - b.0).hypot((p / n) as f64 - b.1), b.2);
        }
    }
    let nm = ticks(410.0, 700.0, 29);
    let mut data = Vec::with_capacity(n * n * nm.len() * 2);
    for w in &nm {
        let k = DYES.map(|(p, s)| dye(w + 5.0, p, s));
        for s in &shape {
            let v = (s[0] * k[0] + s[1] * k[1]) * 3200.0 + 60.0 + rng.noise(25.0);
            data.extend((v.clamp(0.0, 4095.0) as u16).to_le_bytes());
        }
    }
    out.push(Entry {
        name: "Two dyes, lambda scan",
        data,
        channels: channel(12, 0, "Green"),
        dims: xy(n, 2) + &dim(5, nm.len(), 410e-9, 290e-9, "m", 2 * n * n),
        extra: hardware(&[("HyD S 1", 410.0, 710.0)], 405)
            + r#"<LambdaEmission ValidLambdaDetectionDefinition="1" LambdaDetectionBegin="410" LambdaDetectionEnd="710" LambdaDetectionStepSize="10" LambdaDetectionBandWidth="10"/>"#,
    });
    // the same beads seen by two detectors and in transmitted light
    let mut data = vec![0u8; n * n * 3];
    for (c, (a, b)) in [(410.0, 480.0), (520.0, 600.0)].into_iter().enumerate() {
        let k = DYES.map(|(p, s)| (0..200).map(|i| 380.0 + 2.0 * i as f64).filter(|w| *w >= a && *w < b).map(|w| dye(w, p, s)).sum::<f64>() / 40.0);
        for (p, s) in shape.iter().enumerate() {
            data[c * n * n + p] = ((s[0] * k[0] + s[1] * k[1]) * 230.0 + 6.0 + rng.noise(3.0)).clamp(0.0, 255.0) as u8;
        }
    }
    for p in 0..n * n {
        let ring: f64 = bs.iter().map(|b| (-0.5 * ((((p % n) as f64 - b.0).hypot((p / n) as f64 - b.1) - b.2) / 1.3).powi(2)).exp()).sum();
        data[2 * n * n + p] = (150.0 - 70.0 * ring + rng.noise(3.0)).clamp(0.0, 255.0) as u8;
    }
    out.push(Entry {
        name: "Two detectors",
        data,
        channels: channel(8, 0, "Blue") + &channel(8, n * n, "Green") + &channel(8, 2 * n * n, "Gray"),
        dims: xy(n, 1),
        extra: hardware(&[("HyD S 1", 410.0, 480.0), ("HyD S 2", 520.0, 600.0), ("Trans PMT", 0.0, 0.0)], 405),
    });
    // z-stack of coated capsules, shell and core in two channels
    let (n, nz) = (160usize, 64usize);
    let caps: Vec<[f64; 4]> = vec![[52.0, 56.0, 26.0, 24.0], [108.0, 62.0, 36.0, 28.0], [70.0, 114.0, 38.0, 22.0], [122.0, 120.0, 24.0, 18.0]];
    let mut data = vec![0u8; n * n * nz * 2];
    for z in 0..nz {
        for p in 0..n * n {
            let (mut shell, mut core) = (0.0f64, 0.0f64);
            for c in &caps {
                let d = ((p % n) as f64 - c[0]).hypot((p / n) as f64 - c[1]).hypot(z as f64 - c[2]);
                shell += (-0.5 * ((d - c[3]) / 1.8).powi(2)).exp();
                core += ((c[3] * 0.62 - d) / 3.0).clamp(0.0, 1.0);
            }
            data[z * 2 * n * n + p] = (shell * 200.0 + 4.0 + rng.noise(3.0)).clamp(0.0, 255.0) as u8;
            data[(z * 2 + 1) * n * n + p] = (core * 170.0 + 3.0 + rng.noise(3.0)).clamp(0.0, 255.0) as u8;
        }
    }
    out.push(Entry {
        name: "Capsules, z-stack",
        data,
        channels: channel(8, 0, "Green") + &channel(8, n * n, "Magenta"),
        dims: xy(n, 1) + &dim(3, nz, 0.0, (nz - 1) as f64 * UM, "m", 2 * n * n),
        extra: hardware(&[("HyD S 1", 500.0, 560.0), ("HyD S 2", 580.0, 660.0)], 488),
    });
    // dye entering two beads
    let (n, nt) = (160usize, 60usize);
    let mut data = Vec::with_capacity(n * n * nt);
    for t in 0..nt {
        for p in 0..n * n {
            let mut v = 40.0;
            for (x, y, r, tau) in [(58.0, 62.0, 30.0, 22.0), (118.0, 108.0, 18.0, 9.0)] {
                let d = ((p % n) as f64 - x).hypot((p / n) as f64 - y);
                if d < r {
                    v = 8.0 + 120.0 * ((1.0 - (-(t as f64) * 2.0 / tau).exp()) * 1.6 - (r - d) / r).clamp(0.0, 1.0).powf(0.8);
                }
            }
            data.push((v + rng.noise(4.0)).clamp(0.0, 255.0) as u8);
        }
    }
    let stamps: String = (0..nt).map(|t| format!("{:x} ", 133_000_000_000_000_000u64 + t as u64 * 20_000_000)).collect();
    out.push(Entry {
        name: "Dye uptake, time series",
        data,
        channels: channel(8, 0, "Orange"),
        dims: xy(n, 1) + &dim(4, nt, 0.0, (nt - 1) as f64 * 2.0, "s", n * n),
        extra: hardware(&[("HyD S 2", 540.0, 620.0)], 514) + &format!("<TimeStampList NumberOfTimeStamps=\"{nt}\">{}</TimeStampList>", stamps.trim()),
    });
    // packed beads filling with a dye of known diffusion coefficient, drifting a little; the last one is swept away
    let (w, h, nt) = (240usize, 200usize, 60usize);
    let rows = [(37.0, 38.0), (82.0, 40.0), (128.0, 36.0), (176.0, 41.0), (44.0, 84.0), (92.0, 87.0), (139.0, 84.0), (186.0, 90.0), (38.0, 132.0), (88.0, 135.0), (136.0, 131.0), (190.0, 146.0)];
    let radii = [21.0, 22.0, 20.0, 23.0, 21.0, 22.5, 22.0, 21.0, 20.5, 22.0, 21.5, 20.0];
    let x: Vec<f64> = (0..=50).map(|i| i as f64 / 50.0).collect();
    let fills: Vec<Vec<Vec<f64>>> = radii.iter().map(|r| crate::diffusion::simulate(SAMPLE_D / (r * SAMPLE_PX).powi(2), &[0.0; 51], &vec![1.0; nt], 2.0, &x, 8)).collect();
    let mut data = vec![0u8; w * h * nt * 2];
    for t in 0..nt {
        let mut dye = vec![22.0f64; w * h];
        let mut light = vec![165.0f64; w * h];
        for (i, ((cx, cy), r)) in rows.iter().zip(radii).enumerate() {
            let (turn, far) = (i as f64 * 1.7, t as f64 * 0.05);
            let cx = cx + far * turn.cos() + if i == 11 { t.saturating_sub(44) as f64 * 7.0 } else { 0.0 };
            let cy = cy + far * turn.sin();
            for p in 0..w * h {
                let d = ((p % w) as f64 + 0.5 - cx).hypot((p / w) as f64 + 0.5 - cy);
                if d < r + 6.0 {
                    let inside = ((r - d) / 1.2 + 0.5).clamp(0.0, 1.0);
                    let c = crate::math::interp((d / r).min(1.0), &x, &fills[i][t]).unwrap_or(0.0);
                    dye[p] = dye[p] * (1.0 - inside) + inside * (8.0 + 160.0 * c);
                    light[p] -= 85.0 * (-0.5 * ((d - r) / 1.4).powi(2)).exp();
                }
            }
        }
        for p in 0..w * h {
            data[2 * t * w * h + p] = (dye[p] + rng.noise(3.0)).clamp(0.0, 255.0) as u8;
            data[(2 * t + 1) * w * h + p] = (light[p] + rng.noise(3.0)).clamp(0.0, 255.0) as u8;
        }
    }
    let um = SAMPLE_PX * 1e-6;
    out.push(Entry {
        name: "Dye diffusing into beads",
        data,
        channels: channel(8, 0, "Green") + &channel(8, w * h, "Gray"),
        dims: dim(1, w, 0.0, (w - 1) as f64 * um, "m", 1) + &dim(2, h, 0.0, (h - 1) as f64 * um, "m", w) + &dim(4, nt, 0.0, (nt - 1) as f64 * 2.0, "s", 2 * w * h),
        extra: hardware(&[("HyD S 1", 500.0, 560.0), ("Trans PMT", 0.0, 0.0)], 488),
    });
    out
}

/// The diffusion coefficient in the last series, in µm²/s, and the size of its pixels in µm.
pub const SAMPLE_D: f64 = 4.0;
const SAMPLE_PX: f64 = 2.0;

pub fn write(path: &Path) -> std::io::Result<()> {
    let entries = entries();
    let utf16 = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let body: String = entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            format!(
                r#"<Element Name="{}"><Data><Image><ImageDescription><Channels>{}</Channels><Dimensions>{}</Dimensions></ImageDescription>{}</Image></Data><Memory Size="{}" MemoryBlockID="MemBlock_{i}"/><Children/></Element>"#,
                e.name,
                e.channels,
                e.dims,
                e.extra,
                e.data.len()
            )
        })
        .collect();
    let xml = format!(
        r#"<LMSDataContainerHeader Version="2"><Element Name="Sample"><Data><Experiment/></Data><Memory Size="0" MemoryBlockID="MemBlock_x"/><Children>{body}</Children></Element></LMSDataContainerHeader>"#
    );
    let part = path.with_extension("part");
    let mut f = std::io::BufWriter::new(std::fs::File::create(&part)?);
    let text = utf16(&xml);
    f.write_all(&0x70i32.to_le_bytes())?;
    f.write_all(&(text.len() as i32 + 5).to_le_bytes())?;
    f.write_all(b"\x2a")?;
    f.write_all(&(xml.encode_utf16().count() as i32).to_le_bytes())?;
    f.write_all(&text)?;
    for (i, e) in entries.iter().enumerate() {
        let id = format!("MemBlock_{i}");
        f.write_all(&0x70i32.to_le_bytes())?;
        f.write_all(&0i32.to_le_bytes())?;
        f.write_all(b"\x2a")?;
        f.write_all(&(e.data.len() as i64).to_le_bytes())?;
        f.write_all(b"\x2a")?;
        f.write_all(&(id.len() as i32).to_le_bytes())?;
        f.write_all(&utf16(&id))?;
        f.write_all(&e.data)?;
    }
    f.into_inner()?.sync_all()?;
    std::fs::rename(part, path)
}
