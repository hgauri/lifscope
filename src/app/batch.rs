//! Exporting many series at once, and movies.
use super::save::{profile_figure, safe_name};
use super::*;
use crate::export::{self, Notes};
use crate::keep;
use crate::movie::{self, Format, Movie};
use eframe::egui::{DragValue, RichText, Ui, vec2};
use rayon::prelude::*;
use std::path::Path;
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
enum Which {
    Selected,
    File,
    All,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct ExportSettings {
    which: Which,
    stacks: bool,
    pictures: bool,
    /// Every image of a series rather than the one it stands at.
    every: bool,
    curves: bool,
    graphs: bool,
    results: bool,
    movies: bool,
    /// Measure all of them in the regions of the open series.
    shared: bool,
    format: Format,
    fps: f64,
    /// Full size, or reduced by averaging this many pixels.
    reduce: usize,
    /// Through the planes of a stack that also has time points.
    depth: bool,
    stamp: bool,
    names: bool,
    /// The ffmpeg program, if it was chosen by hand.
    ffmpeg: Option<PathBuf>,
}

impl ExportSettings {
    fn ffmpeg(&self) -> Option<PathBuf> {
        self.ffmpeg.clone().filter(|p| p.is_file()).or_else(movie::ffmpeg)
    }
}

impl Default for ExportSettings {
    fn default() -> Self {
        let format = if movie::ffmpeg().is_some() { Format::Mp4 } else { Format::Gif };
        ExportSettings { which: Which::All, stacks: false, pictures: true, every: false, curves: true, graphs: true, results: true, movies: false, shared: false, format, fps: 10.0, reduce: 1, depth: false, stamp: true, names: true, ffmpeg: None }
    }
}

/// The dialog that is open.
#[derive(Clone, Copy, Default)]
pub(super) struct Asked {
    /// A movie of the open series instead of files for many.
    movie: bool,
    /// Its first and last image, counted from 1.
    span: (usize, usize),
    mp4: bool,
}

/// Everything the work needs, so that the window can be used meanwhile.
struct Batch {
    /// The series and how they were left.
    list: Vec<(SeriesRef, Look)>,
    regions: Option<Marks>,
    reference: Option<SeriesRef>,
    settings: Settings,
}

/// The first of `name.end`, `name (2).end`, … that is not there yet: nothing is overwritten.
pub(super) fn unused(folder: &Path, name: &str, end: &str) -> PathBuf {
    let dot = if end.is_empty() { "" } else { "." };
    (1..).map(|i| folder.join(if i == 1 { format!("{name}{dot}{end}") } else { format!("{name} ({i}){dot}{end}") })).find(|p| !p.exists()).unwrap()
}

/// Brings a series to the state it has once it was opened: automatic ranges, and the image to begin with.
fn settle(s: &SeriesRef, mut look: Look, ranges: bool) -> Look {
    let series = s.get();
    let (every, reduce) = thumb_scale(series);
    let t = look.t;
    for (ch, c) in look.channels.iter_mut().enumerate().filter(|c| ranges && c.1.on && c.1.auto) {
        let r = (0..series.planes()).step_by(every).collect::<Vec<_>>().into_par_iter().filter_map(|k| data::auto_range(std::iter::once(&data::plane(&PlaneKey { series: s.clone(), ch, k, t, reduce })))).reduce_with(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        if let Some(r) = r {
            (c.lo, c.hi) = r;
        }
    }
    if !look.chosen {
        let ch = look.channels.iter().position(|c| c.on).unwrap_or(0);
        look.k = first_plane(series, &data::curve(&CurveKey { series: s.clone(), ch, t, roi: None }).mean);
        look.chosen = true;
    }
    look
}

/// The curves the graph would show for this series alone.
fn curves(s: &SeriesRef, look: &Look, reference: Option<&SeriesRef>, o: &Options) -> Vec<Line> {
    let mut o = *o;
    if !fit_suits(o.fit, s.get().kind()) {
        o.fit = Fit::None;
    }
    let here = s.get().axis_values()[look.k];
    let mut lines: Vec<Line> = wanted_curves(std::slice::from_ref(s), look)
        .iter()
        .map(|(label, color, key)| {
            let base = base_of(&o, look, reference, key).map(|b| (data::curve(&b), b));
            line_of((label, *color, key), &data::curve(key), base.as_ref().map(|(c, b)| (b, c)), &o, here)
        })
        .collect();
    if o.compare != Compare::None && lines.len() > 1 {
        lines.extend(profile::compare(&lines[0], &lines[1], o.compare));
    }
    lines
}

/// The images a movie runs through, as plane and time.
fn frames(s: &Series, look: &Look, depth: bool) -> Vec<(usize, usize)> {
    if s.times() > 1 && !depth { (0..s.times()).map(|t| (look.k, t)).collect() } else { (0..s.planes()).map(|k| (k, look.t)).collect() }
}

fn film(s: &SeriesRef, look: &Look, frames: &[(usize, usize)], path: &Path, set: &Settings, tick: &mut dyn FnMut(f32) -> bool) -> Result<(), String> {
    let (o, series) = (&set.export, s.get());
    let xs = series.axis_values();
    let times = series.dim(crate::lif::T).map(|d| d.values()).unwrap_or_default();
    let through_time = frames.len() > 1 && frames[0].1 != frames[1].1;
    let on: Vec<_> = look.channels.iter().enumerate().filter(|c| c.1.on).collect();
    let mut notes = Notes { pixel_um: series.pixel_um().filter(|_| set.scale_bar).map(|p| p * o.reduce as f64), ..Default::default() };
    if o.names && on.len() > 1 {
        notes.names = on.iter().map(|(i, c)| (channel_name(series, *i), lut::colour(c.lut, 550.0).map(|v| ((v * 0.75 + 0.25) * 255.0) as u8))).collect();
    }
    let draw = |&(k, t): &(usize, usize)| {
        let (rgba, w, h) = merged(s, look, k, t, o.reduce)?;
        let stamp = match (o.stamp, through_time) {
            (false, _) => String::new(),
            (_, true) if series.dim(crate::lif::T).is_some_and(|d| d.unit == "s") => clock(times[t]),
            (_, true) => format!("Frame {}", t + 1),
            _ => App::plane_name(series, &xs, k),
        };
        Ok::<_, String>((export::annotate(rgba, w, h, &Notes { stamp, ..notes.clone() })?, w, h))
    };
    let mut out: Option<Movie> = None;
    let mut done = 0;
    // a few at a time side by side, written in order
    for part in frames.chunks(8) {
        for f in part.par_iter().map(draw).collect::<Vec<_>>() {
            let (rgba, w, h) = f?;
            if out.is_none() {
                out = Some(Movie::new(path, o.format, (w, h), o.fps, o.ffmpeg().as_deref())?);
            }
            out.as_mut().unwrap().add(rgba)?;
            done += 1;
            if !tick(done as f32 / frames.len() as f32) {
                return Err("Cancelled".into());
            }
        }
    }
    out.ok_or("There is nothing to show")?.finish()
}

impl Batch {
    /// All files of one series; what goes into the table of all of them comes back.
    fn one(&self, s: &SeriesRef, look: Look, folder: &Path, tick: &mut dyn FnMut(f32) -> bool) -> Result<String, String> {
        let (o, series, name) = (&self.settings.export, s.get(), safe_name(s));
        let mut look = settle(s, look, o.pictures || o.movies);
        if let Some(m) = &self.regions {
            (look.regions, look.backdrop) = (m.regions.clone(), m.backdrop);
        }
        let many = series.planes() * series.times() > 1;
        let parts = [o.stacks, o.pictures, o.movies && many].iter().filter(|p| **p).count().max(1) as f32;
        let mut base = 0.0;
        let bar = |rgba: Vec<u8>, w, h, path: &Path| export::save_picture(rgba, w, h, series.pixel_um().filter(|_| self.settings.scale_bar), path);
        if o.stacks {
            export::save_tiff(&s.file, s.idx, &unused(folder, &name, "tif"), |p| tick(p / parts))?;
            base += 1.0 / parts;
        }
        if o.pictures {
            if o.every && many {
                let own = unused(folder, &name, "");
                std::fs::create_dir(&own).map_err(|e| e.to_string())?;
                let (nk, nt) = (series.planes(), series.times());
                let digits = |n: usize| n.to_string().len();
                let mut done = 0;
                for t in 0..nt {
                    for k in 0..nk {
                        let (rgba, w, h) = merged(s, &look, k, t, 1)?;
                        let mut file = name.clone();
                        if nt > 1 {
                            file += &format!("_t{:0w$}", t + 1, w = digits(nt));
                        }
                        if nk > 1 {
                            file += &format!("_{}{:0w$}", if series.kind() == Kind::Time { "t" } else { "z" }, k + 1, w = digits(nk));
                        }
                        bar(rgba, w, h, &own.join(file + ".png"))?;
                        done += 1;
                        if !tick(base + done as f32 / (nk * nt) as f32 / parts) {
                            return Err("Cancelled".into());
                        }
                    }
                }
            } else {
                let (rgba, w, h) = merged(s, &look, look.k, look.t, 1)?;
                bar(rgba, w, h, &unused(folder, &name, "png"))?;
            }
            base += 1.0 / parts;
        }
        let lines = if o.curves || o.graphs || o.results { curves(s, &look, self.reference.as_ref(), &self.settings.options) } else { vec![] };
        if o.curves && series.planes() > 1 {
            let text = profile::table(&lines, App::axis_label(series), ',');
            keep::write_table(&unused(folder, &format!("{name}_curves"), "csv"), &text)?;
        }
        if o.graphs && series.planes() > 1 {
            export::save_figure(&profile_figure(s, &lines, &self.settings), &unused(folder, &format!("{name}_graph"), "png"), 300.0)?;
        }
        if o.movies && many {
            film(s, &look, &frames(series, &look, o.depth), &unused(folder, &name, o.format.ending()), &self.settings, &mut |p| tick(base + p / parts))?;
        }
        let xs = series.axis_values();
        let (file, place) = (profile::quote(&s.file.file_name()), App::plane_name(series, &xs, look.k));
        let mut rows = String::new();
        for l in lines.iter().filter(|_| o.results) {
            let i = look.k.min(l.y.len() - 1);
            let text = |v: Option<&f64>| v.filter(|v| v.is_finite()).map_or(String::new(), |v| v.to_string());
            for row in profile::peak_rows(std::slice::from_ref(l), ',').lines().skip(1) {
                rows += &format!("{file},{},{},{},{},{},{row},{}\n", profile::quote(&series.path), profile::quote(&place), series.unit(), text(l.y.get(i)), text(l.sd.get(i)), profile::quote(&l.note));
            }
        }
        Ok(rows)
    }

    /// Every series in turn. One that fails does not stop the others.
    fn run(self, folder: &Path, mut tick: impl FnMut(f32) -> bool) -> Result<String, String> {
        let n = self.list.len();
        let (mut table, mut failed, mut damaged) = (String::new(), vec![], vec![]);
        std::fs::create_dir_all(folder).map_err(|e| format!("Nothing was exported, because the folder {} cannot be used: {e}", folder.display()))?;
        for (i, (s, look)) in self.list.iter().enumerate() {
            if !tick(i as f32 / n as f32) {
                return Ok("Export cancelled. The files written so far are kept.".into());
            }
            match self.one(s, look.clone(), folder, &mut |p| tick((i as f32 + p) / n as f32)) {
                Ok(rows) => table += &rows,
                Err(e) if e == "Cancelled" => return Ok("Export cancelled. The files written so far are kept.".into()),
                Err(e) => failed.push((s.get().name.clone(), e)),
            }
            if let Some(d) = s.get().damage() {
                damaged.push((s.get().name.clone(), d));
            }
        }
        if self.settings.export.results && !table.is_empty() {
            let head = profile::peak_rows(&[], ',');
            keep::write_table(&unused(folder, "results", "csv"), &format!("File,Series,Image shown,Unit of the axis,Value there,SD of the pixels there,{},Note\n{table}", head.trim_end()))?;
        }
        let into = files::name_of(folder);
        let mut said = match failed.len() {
            0 => format!("Exported {n} series to {into}"),
            f => format!("Exported {} of {n} series to {into}. Not exported: {}", n - f, reasons(&failed)),
        };
        if !damaged.is_empty() {
            said += &format!(". Damaged, so images are partly black and values are missing: {}", reasons(&damaged));
        }
        if failed.is_empty() && damaged.is_empty() { Ok(said) } else { Err(said) }
    }
}

/// Every reason once, with the first few series it stopped.
fn reasons(failed: &[(String, String)]) -> String {
    let mut seen: Vec<(&str, Vec<&str>)> = vec![];
    for (name, why) in failed {
        match seen.iter_mut().find(|s| s.0 == why) {
            Some(s) => s.1.push(name),
            None => seen.push((why, vec![name])),
        }
    }
    let more = seen.len().saturating_sub(3);
    let mut out: Vec<String> = seen
        .iter()
        .take(3)
        .map(|(why, names)| {
            let rest = names.len().saturating_sub(3);
            format!("{}{} ({why})", names[..names.len() - rest].join(", "), if rest > 0 { format!(" and {rest} more") } else { String::new() })
        })
        .collect();
    if more > 0 {
        out.push(format!("others for {more} more reasons"));
    }
    out.join("; ")
}

impl App {
    pub(super) fn open_export(&mut self, movie: bool) {
        let Some(s) = self.current() else { return };
        self.settings.export.reduce = if movie { self.settings.export.reduce } else { 1 };
        let n = frames(s.get(), &self.looks[&s], self.settings.export.depth).len();
        self.asked = Asked { movie, span: (1, n), mp4: self.settings.export.ffmpeg().is_some() };
        if !self.asked.mp4 && self.settings.export.format == Format::Mp4 {
            self.settings.export.format = Format::Gif;
        }
        self.dialog = Some(Dialog::Export);
    }

    fn chosen(&self) -> Vec<SeriesRef> {
        let of = |f: &Arc<Lif>| (0..f.series.len()).map(|idx| SeriesRef { file: f.clone(), idx }).collect::<Vec<_>>();
        match self.settings.export.which {
            Which::Selected => self.selected.clone(),
            Which::File => self.current().map_or(vec![], |s| of(&s.file)),
            Which::All => self.files.iter().flat_map(of).collect(),
        }
    }

    fn movie_form(&mut self, ui: &mut Ui) {
        let mut mp4 = self.asked.mp4;
        let mut choose = false;
        let o = &mut self.settings.export;
        theme::row(ui, "Format", |ui| {
            let mut options = vec![(Format::Avi, "AVI, Motion JPEG"), (Format::Gif, "Animated GIF")];
            if mp4 {
                options.insert(0, (Format::Mp4, "MP4, H.264"));
            }
            theme::pick(ui, "movie format", &mut o.format, &options)
        });
        if !mp4 || o.format == Format::Mp4 {
            theme::row(ui, "Written by", |ui| {
                choose = ui.button("Choose…").on_hover_text("Choose the ffmpeg program that writes MP4").clicked();
                let exe = o.ffmpeg();
                let text = exe.as_ref().map_or("ffmpeg not found".into(), |p| p.display().to_string());
                ui.add(egui::Label::new(RichText::new(&text).small().color(theme::MUTED)).truncate()).on_hover_text(text);
            });
        }
        if !mp4 {
            theme::hint(ui, "MP4 needs the free program ffmpeg (ffmpeg.org).");
        }
        if choose && let Some(p) = rfd::FileDialog::new().set_title("Choose the ffmpeg program").pick_file() {
            (o.ffmpeg, mp4) = (Some(p), true);
            self.asked.mp4 = mp4;
        }
        theme::row(ui, "Speed", |ui| theme::number(ui, 130.0, DragValue::new(&mut o.fps).range(0.5..=50.0).speed(0.1).max_decimals(1).suffix(" frames/s")));
        theme::row(ui, "Size", |ui| theme::pick(ui, "movie size", &mut o.reduce, &[(1, "Full"), (2, "Half"), (4, "A quarter")]));
        ui.checkbox(&mut self.settings.scale_bar, "Scale bar");
        ui.checkbox(&mut o.stamp, "Time, depth or wavelength");
        ui.checkbox(&mut o.names, "Channel names, if there are several");
    }

    /// Returns true once the dialog is done.
    pub(super) fn export_dialog(&mut self, ui: &mut Ui) -> bool {
        let Some(s) = self.current() else { return true };
        let movie = self.asked.movie;
        ui.set_width(400.0);
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.label(RichText::new(if movie { "Export movie" } else { "Export several series" }).font(theme::strong(theme::TITLE)));
        ui.add_space(4.0);
        let mut ready = true;
        if movie {
            let series = s.get().clone();
            theme::hint(ui, format!("{}, with the channels, colours and contrast it has now.", series.name));
            if series.times() > 1 && series.planes() > 1 {
                let before = self.settings.export.depth;
                let planes = if series.kind() == Kind::Lambda { "The wavelengths" } else { "The planes" };
                theme::row(ui, "Runs through", |ui| theme::pick(ui, "movie axis", &mut self.settings.export.depth, &[(false, "Time"), (true, planes)]));
                if before != self.settings.export.depth {
                    self.asked.span = (1, frames(&series, &self.looks[&s], !before).len());
                }
            }
            let n = frames(&series, &self.looks[&s], self.settings.export.depth).len();
            let (a, b) = &mut self.asked.span;
            theme::row(ui, "Images", |ui| {
                theme::number(ui, 70.0, DragValue::new(a).range(1..=*b).speed(0.2));
                ui.label("to");
                theme::number(ui, 70.0, DragValue::new(b).range(*a..=n).speed(0.2));
                ui.label(RichText::new(format!("{} s long", crate::math::fmt((*b - *a + 1) as f64 / self.settings.export.fps))).color(theme::MUTED));
            });
            self.movie_form(ui);
        } else {
            let all: usize = self.files.iter().map(|f| f.series.len()).sum();
            let options = [(Which::Selected, format!("Selected in the explorer ({})", self.selected.len())), (Which::File, format!("All of {} ({})", s.file.file_name(), s.file.series.len())), (Which::All, format!("All that are open ({all})"))];
            let options: Vec<(Which, &str)> = options.iter().map(|o| (o.0, o.1.as_str())).collect();
            theme::row(ui, "Series", |ui| theme::pick(ui, "which series", &mut self.settings.export.which, &options));
            ui.add_space(4.0);
            let o = &mut self.settings.export;
            ui.checkbox(&mut o.stacks, "Recorded images as TIFF stacks");
            ui.checkbox(&mut o.pictures, "Pictures as PNG, with colours and contrast");
            if o.pictures {
                ui.indent("pictures", |ui| {
                    ui.radio_value(&mut o.every, false, "The image each series stands at");
                    ui.radio_value(&mut o.every, true, "Every image, in a folder for each series");
                });
            }
            ui.checkbox(&mut o.curves, "Curves as CSV");
            ui.checkbox(&mut o.graphs, "Graphs as PNG");
            ui.checkbox(&mut o.results, "One results table for all of them");
            let marked = self.looks.get(&s).is_some_and(|l| !l.regions.is_empty() || l.backdrop.is_some());
            if marked && (o.curves || o.graphs || o.results) {
                ui.indent("regions", |ui| {
                    ui.radio_value(&mut o.shared, false, "Measured in the regions of each series");
                    ui.radio_value(&mut o.shared, true, format!("Measured in the regions of {}", s.get().name));
                });
            }
            ui.checkbox(&mut o.movies, "Movies");
            ready = o.stacks || o.pictures || o.curves || o.graphs || o.results || o.movies;
            if o.movies {
                ui.indent("movies", |ui| self.movie_form(ui));
            }
            theme::hint(ui, "Contrast, background, scale and fits are those of the window. Files that exist are kept; new ones get a number.");
        }
        ui.add_space(8.0);
        let mut close = false;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add_enabled(ready, egui::Button::new(if movie { "Save as…" } else { "Choose folder…" }).min_size(vec2(0.0, theme::CONTROL))).clicked() {
                let ctx = ui.ctx().clone();
                close = if movie {
                    let end = self.settings.export.format.ending();
                    self.ask(&s, "", "Movie", end).map(|p| self.start_movie(p, &ctx)).is_some()
                } else {
                    let mut d = rfd::FileDialog::new();
                    if let Some(dir) = s.file.path.parent() {
                        d = d.set_directory(dir);
                    }
                    d.pick_folder().map(|p| self.start_export(p, &ctx)).is_some()
                };
            }
            close |= ui.button("Cancel").clicked();
        });
        close
    }

    /// Runs long work beside the window; it gets a way to report how far it is, which answers false once it should stop.
    fn aside(&mut self, ctx: &egui::Context, work: impl FnOnce(&mut dyn FnMut(f32) -> bool) -> Result<String, String> + Send + 'static) {
        self.begin("Exporting");
        let (tx, cancel, ctx) = (self.news.0.clone(), self.cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut last = Instant::now();
            let r = work(&mut |p| {
                if last.elapsed().as_millis() > 60 {
                    last = Instant::now();
                    let _ = tx.send(News::Progress(p));
                    ctx.request_repaint();
                }
                !cancel.load(Ordering::Relaxed)
            });
            let _ = tx.send(News::Saved(r));
            ctx.request_repaint();
        });
    }

    fn start_export(&mut self, folder: PathBuf, ctx: &egui::Context) {
        let regions = self.current().filter(|_| self.settings.export.shared).map(|s| &self.looks[&s]).map(|l| Marks { regions: l.regions.clone(), backdrop: l.backdrop });
        let list = self.chosen().into_iter().map(|s| (self.looks.get(&s).cloned().unwrap_or_else(|| self.begin_look(&s)), s)).map(|(l, s)| (s, l)).collect();
        let b = Batch { list, regions, reference: self.reference.clone(), settings: self.settings.clone() };
        self.aside(ctx, move |tick| b.run(&folder, tick));
    }

    fn start_movie(&mut self, path: PathBuf, ctx: &egui::Context) {
        let Some(s) = self.current() else { return };
        let (look, set, (a, b)) = (self.looks[&s].clone(), self.settings.clone(), self.asked.span);
        self.aside(ctx, move |tick| {
            let all = frames(s.get(), &look, set.export.depth);
            let name = files::name_of(&path);
            super::save::outcome(&name, s.get(), film(&s, &look, &all[a - 1..b], &path, &set, tick))
        });
    }

    #[cfg(any(debug_assertions, feature = "script"))]
    /// Scripted check: a movie file, or a folder and the letters of what goes there.
    pub(super) fn demo_export(&mut self, rest: &str, ctx: &egui::Context) {
        let (path, what) = rest.rsplit_once(' ').unwrap();
        let o = &mut self.settings.export;
        if what == "movie" {
            o.format = [Format::Mp4, Format::Avi, Format::Gif].into_iter().find(|f| path.ends_with(f.ending())).unwrap();
            self.open_export(true);
            self.dialog = None;
            return self.start_movie(path.into(), ctx);
        }
        let has = |c: char| what.contains(c);
        (o.which, o.stacks, o.pictures, o.every, o.curves, o.graphs, o.results, o.movies, o.shared) = (if has('s') { Which::Selected } else { Which::All }, has('t'), has('p'), has('e'), has('c'), has('g'), has('r'), has('m'), has('R'));
        self.start_export(path.into(), ctx);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_reason_is_given_once() {
        let failed: Vec<(String, String)> = (0..86).map(|i| (format!("S{i}"), if i == 85 { "no" } else { "disk full" }.into())).collect();
        assert_eq!(super::reasons(&failed), "S0, S1, S2 and 82 more (disk full); S85 (no)");
    }
}
