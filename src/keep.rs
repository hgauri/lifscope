//! Looking after files: the originals that are open are never written over, and a new file gets its name only once it is complete.
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static OPEN: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);

/// The files that an opened recording came from. As long as it lives, nothing can be saved over them.
#[derive(Debug)]
pub struct Originals(Vec<PathBuf>);

impl Originals {
    pub fn new<P: AsRef<Path>>(paths: &[P]) -> Originals {
        let paths: Vec<PathBuf> = paths.iter().map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.as_ref().into())).collect();
        OPEN.lock().unwrap().extend(paths.iter().cloned());
        Originals(paths)
    }
}

impl Drop for Originals {
    fn drop(&mut self) {
        let mut open = OPEN.lock().unwrap();
        for p in &self.0 {
            // the same file can be open more than once
            if let Some(i) = open.iter().position(|o| o == p) {
                open.swap_remove(i);
            }
        }
    }
}

/// Whether a path, however it is written, leads to a file that is open.
pub fn is_original(path: &Path) -> bool {
    std::fs::canonicalize(path).is_ok_and(|p| OPEN.lock().unwrap().iter().any(|o| *o == p || same(o, &p)))
}

/// Two names for one file, such as "Scan.lif" and "scan.lif" on a Mac, where the disk takes them for the same.
#[cfg(unix)]
fn same(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
    id(a).is_some_and(|i| Some(i) == id(b))
}

/// On Windows a complete path is always spelled as on the disk.
#[cfg(not(unix))]
fn same(_: &Path, _: &Path) -> bool {
    false
}

/// A file on its way: it has another name until `done`, and is removed if it never gets there.
pub struct Part {
    part: PathBuf,
    path: PathBuf,
}

impl Part {
    /// The ending is kept, because some programs go by it.
    pub fn new(path: &Path) -> Result<Part, String> {
        if is_original(path) {
            return Err("this is an original that is open, and originals are never changed. Choose another name".into());
        }
        let stem = path.file_stem().ok_or("it has no name")?.to_string_lossy();
        let end = path.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
        Ok(Part { part: path.with_file_name(format!("{stem}.{}.part{end}", std::process::id())), path: path.into() })
    }

    pub fn file(&self) -> &Path {
        &self.part
    }

    /// Gives the complete and closed file its name.
    pub fn done(self) -> Result<(), String> {
        // it can have been opened meanwhile
        if is_original(&self.path) {
            return Err("this is an original that is open, and originals are never changed. Choose another name".into());
        }
        std::fs::rename(&self.part, &self.path).map_err(|e| e.to_string())
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.part);
    }
}

/// Writes a file as a whole or not at all.
pub fn write(path: &Path, bytes: impl AsRef<[u8]>) -> Result<(), String> {
    let part = Part::new(path)?;
    let mut f = BufWriter::new(File::create(part.file()).map_err(|e| e.to_string())?);
    f.write_all(bytes.as_ref()).and_then(|()| f.flush()).map_err(|e| e.to_string())?;
    drop(f);
    part.done()
}

/// Writes a table; the mark at the start lets Excel read µ and R² correctly.
pub fn write_table(path: &Path, text: &str) -> Result<(), String> {
    write(path, format!("\u{feff}{text}"))
}
