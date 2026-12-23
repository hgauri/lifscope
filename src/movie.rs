//! Movies: MP4 through ffmpeg when it is installed, AVI (Motion JPEG) and animated GIF without any other program.
use image::codecs::{gif::GifEncoder, gif::Repeat, jpeg::JpegEncoder};
use crate::keep::Part;
use image::{Delay, ExtendedColorType, Frame, RgbaImage};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::process::{Child, Command, Stdio};

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Format {
    Mp4,
    Avi,
    Gif,
}

impl Format {
    pub fn ending(self) -> &'static str {
        match self {
            Format::Mp4 => "mp4",
            Format::Avi => "avi",
            Format::Gif => "gif",
        }
    }
}

/// The ffmpeg program on the PATH, or where it is usually put: a Mac program does not see the PATH of the terminal. A file that only lies next to this program is not
/// trusted: in a folder of downloads it could be anything.
pub fn ffmpeg() -> Option<PathBuf> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let usual = if cfg!(target_os = "macos") {
        ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/opt/local/bin/ffmpeg"]
    } else {
        [r"C:\ffmpeg\ffmpeg.exe", r"C:\ffmpeg\bin\ffmpeg.exe", r"C:\Program Files\ffmpeg\bin\ffmpeg.exe"]
    }
    .map(PathBuf::from);
    std::env::split_paths(&path).filter(|p| p.is_absolute()).map(|p| p.join(name)).chain(usual).find(|p| p.is_file())
}

const LIMIT: u64 = 2 << 30;

enum To {
    Mp4(Child),
    Avi { file: BufWriter<File>, sizes: Vec<u32>, at: u64 },
    Gif(Box<GifEncoder<Told>>, Arc<Mutex<Option<String>>>),
    /// Closed.
    None,
}

/// A file that tells what went wrong even in its last bytes, which the GIF encoder writes on its way out without a word.
struct Told(BufWriter<File>, Arc<Mutex<Option<String>>>);

impl Told {
    fn note<T>(&self, r: std::io::Result<T>) -> std::io::Result<T> {
        r.inspect_err(|e| *self.1.lock().unwrap() = Some(e.to_string()))
    }
}

impl Write for Told {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let r = self.0.write(b);
        self.note(r)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        let r = self.0.flush();
        self.note(r)
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

/// Takes the pictures one by one, all of the same size.
pub struct Movie {
    to: To,
    /// Written under another name until it is complete.
    part: Option<Part>,
    size: (usize, usize),
    fps: f64,
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Movie {
    /// `ffmpeg` is needed for MP4 only.
    pub fn new(path: &Path, format: Format, size: (usize, usize), fps: f64, ffmpeg: Option<&Path>) -> Result<Movie, String> {
        let part = Part::new(path)?;
        let create = || File::create(part.file()).map(BufWriter::new).map_err(text);
        let to = match format {
            Format::Mp4 => {
                let exe = ffmpeg.ok_or("MP4 needs the free program ffmpeg (ffmpeg.org). AVI and GIF work without it.")?;
                let mut c = Command::new(exe);
                // H.264 needs even sides: one row or column of black is added where they are not
                c.args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{}x{}", size.0, size.1), "-r", &fps.to_string(), "-i", "-"])
                    .args(["-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2", "-c:v", "libx264", "-preset", "medium", "-crf", "17", "-pix_fmt", "yuv420p", "-movflags", "+faststart"])
                    .arg(part.file())
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped());
                #[cfg(windows)]
                std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // no console window
                To::Mp4(c.spawn().map_err(|e| format!("ffmpeg did not start: {e}"))?)
            }
            Format::Avi => {
                let mut file = create()?;
                file.write_all(&avi_head(size, fps, &[], 0)).map_err(text)?;
                To::Avi { file, sizes: vec![], at: 0 }
            }
            Format::Gif => {
                let trouble = Arc::new(Mutex::new(None));
                let mut e = GifEncoder::new_with_speed(Told(create()?, trouble.clone()), 10);
                e.set_repeat(Repeat::Infinite).map_err(text)?;
                To::Gif(Box::new(e), trouble)
            }
        };
        Ok(Movie { to, part: Some(part), size, fps })
    }

    /// One more picture, RGBA.
    pub fn add(&mut self, rgba: Vec<u8>) -> Result<(), String> {
        let (w, h) = (self.size.0 as u32, self.size.1 as u32);
        match &mut self.to {
            To::Mp4(c) => {
                if c.stdin.as_mut().unwrap().write_all(&rgba).is_err() {
                    return Err(said(c));
                }
            }
            To::Avi { file, sizes, at } => {
                let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
                let mut jpeg = vec![];
                JpegEncoder::new_with_quality(&mut jpeg, 95).encode(&rgb, w, h, ExtendedColorType::Rgb8).map_err(text)?;
                let n = jpeg.len() as u32;
                jpeg.resize(jpeg.len().next_multiple_of(2), 0);
                *at += jpeg.len() as u64 + 8;
                if *at > LIMIT {
                    return Err("The movie is larger than 2 GB, the limit of an AVI file. Take fewer frames, or MP4.".into());
                }
                file.write_all(b"00dc").and_then(|()| file.write_all(&n.to_le_bytes())).and_then(|()| file.write_all(&jpeg)).map_err(text)?;
                sizes.push(n);
            }
            To::None => return Err("The movie is closed".into()),
            To::Gif(e, _) => {
                // players show frames shorter than 20 ms at their own speed
                let ms = (1000.0 / self.fps).round().max(20.0) as u32;
                let image = RgbaImage::from_raw(w, h, rgba).ok_or("The picture is damaged")?;
                e.encode_frame(Frame::from_parts(image, 0, 0, Delay::from_numer_denom_ms(ms, 1))).map_err(text)?;
            }
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), String> {
        match &mut self.to {
            To::Mp4(c) => {
                drop(c.stdin.take());
                let why = said(c);
                if !c.wait().is_ok_and(|s| s.success()) {
                    return Err(why);
                }
            }
            To::Avi { file, sizes, at } => {
                let mut index = b"idx1".to_vec();
                index.extend((sizes.len() as u32 * 16).to_le_bytes());
                let mut from = 4u32;
                for n in sizes.iter() {
                    index.extend(b"00dc");
                    [0x10, from, *n].iter().for_each(|v| index.extend(v.to_le_bytes()));
                    from += n.next_multiple_of(2) + 8;
                }
                file.write_all(&index).and_then(|()| file.seek(SeekFrom::Start(0))).and_then(|_| file.write_all(&avi_head(self.size, self.fps, sizes, *at as u32))).and_then(|()| file.flush()).map_err(text)?;
            }
            To::Gif(..) | To::None => {}
        }
        // the file is closed before it gets its name
        if let To::Gif(e, trouble) = std::mem::replace(&mut self.to, To::None) {
            drop(e);
            if let Some(e) = trouble.lock().unwrap().take() {
                return Err(e);
            }
        }
        self.part.take().ok_or("The movie is closed")?.done()
    }
}

impl Drop for Movie {
    fn drop(&mut self) {
        if let To::Mp4(c) = &mut self.to {
            let _ = c.kill();
            let _ = c.wait();
        }
        // the file is closed before what is unfinished is removed
        self.to = To::None;
    }
}

/// What ffmpeg complained about.
fn said(c: &mut Child) -> String {
    drop(c.stdin.take());
    let mut s = String::new();
    if let Some(e) = &mut c.stderr {
        let _ = e.read_to_string(&mut s);
    }
    format!("ffmpeg could not write the movie. {}", s.lines().last().unwrap_or_default())
}

/// Everything before the pictures; its length does not depend on them.
fn avi_head((w, h): (usize, usize), fps: f64, sizes: &[u32], data: u32) -> Vec<u8> {
    let (w, h, n) = (w as u32, h as u32, sizes.len() as u32);
    let largest = sizes.iter().copied().max().unwrap_or(0);
    let rate = (fps * 1000.0).round() as u32;
    let mut b = vec![];
    let put = |b: &mut Vec<u8>, v: &[u32]| v.iter().for_each(|v| b.extend(v.to_le_bytes()));
    b.extend(b"RIFF");
    // the size of the file without these 8 bytes: this header, the pictures and the index
    put(&mut b, &[224 - 8 + data + 8 + 16 * n]);
    b.extend(b"AVI LIST");
    put(&mut b, &[192]);
    b.extend(b"hdrlavih");
    put(&mut b, &[56, (1e6 / fps).round() as u32, (largest as f64 * fps) as u32, 0, 0x10, n, 0, 1, largest, w, h, 0, 0, 0, 0]);
    b.extend(b"LIST");
    put(&mut b, &[116]);
    b.extend(b"strlstrh");
    put(&mut b, &[56]);
    b.extend(b"vidsMJPG");
    put(&mut b, &[0, 0, 0, 1000, rate, 0, n, largest, u32::MAX, 0, 0]);
    b.extend([w as u16, h as u16].iter().flat_map(|v| v.to_le_bytes()));
    b.extend(b"strf");
    put(&mut b, &[40, 40, w, h, 1 | 24 << 16]);
    b.extend(b"MJPG");
    put(&mut b, &[w * h * 3, 0, 0, 0, 0]);
    b.extend(b"LIST");
    put(&mut b, &[data + 4]);
    b.extend(b"movi");
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_has_the_length_it_says() {
        let h = avi_head((10, 10), 5.0, &[7, 8], 34);
        assert_eq!(h.len(), 224);
        assert_eq!(&h[8..12], b"AVI ");
        assert_eq!(&h[20 + 192..24 + 192], b"LIST"); // the second list begins where the first one ends
        assert_eq!(&h[220..], b"movi");
    }
}
