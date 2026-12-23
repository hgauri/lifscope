//! Saving and copying images, graphs and tables.
use super::*;
use crate::export::{self, Labels};
use std::sync::atomic::Ordering;

/// Part of the window to keep once egui hands over the frame; without a path it goes to the clipboard.
pub(super) struct Snapshot {
    area: egui::Rect,
    path: Option<PathBuf>,
}

/// File and series as a name that every system allows.
pub(super) fn safe_name(s: &SeriesRef) -> String {
    let stem = s.file.path.file_stem().unwrap_or_default().to_string_lossy();
    // an image is a file and its only series at once
    let name = if s.file.picture && s.file.series.len() == 1 { s.get().path.clone() } else { format!("{stem}_{}", s.get().path) };
    name.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect()
}

/// The graph of the profile, for a page.
pub(super) fn profile_figure(s: &SeriesRef, lines: &[Line], set: &Settings) -> String {
    let ions = if s.get().kind() == Kind::Lambda { &set.ions } else { &BTreeSet::new() };
    let marks = ions.iter().filter_map(|i| crate::math::IONS.get(*i)).flat_map(|(ion, c, l)| l.iter().map(move |(nm, level)| (*nm, format!("{ion} {level}"), *c))).collect();
    let o = &set.options;
    let labels = Labels { x: App::axis_label(s.get()).into(), y: App::value_label(o).into(), y2: if o.compare == Compare::Ratio { "Ratio" } else { "Difference" }.into(), marks };
    export::figure_svg(lines, &labels, o.sd, set.dark_figure, (120.0, 80.0))
}

impl App {
    /// Suggested name: file, series and what it shows, safe for every system.
    fn suggest(&self, s: &SeriesRef, what: &str, ext: &str) -> String {
        format!("{}{what}.{ext}", safe_name(s))
    }

    pub(super) fn ask(&self, s: &SeriesRef, what: &str, kind: &str, ext: &str) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new().add_filter(kind, &[ext]).set_file_name(self.suggest(s, what, ext));
        if let Some(dir) = s.file.path.parent() {
            d = d.set_directory(dir);
        }
        d.save_file().map(|p| if p.extension().is_some() { p } else { p.with_extension(ext) })
    }

    /// The image area as it is on screen.
    pub(super) fn copy_view(&mut self, ctx: &egui::Context) {
        self.snapshot = Some(Snapshot { area: self.stage, path: None });
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
    }

    /// The curves or the results as a table, to a file or for pasting into Excel or Origin.
    pub(super) fn save_numbers(&mut self, ctx: &egui::Context, curves: bool, copy: bool) {
        let Some(s) = self.current() else { return };
        if !copy && self.comparing() {
            return self.save_comparison();
        }
        let sep = if copy { '\t' } else { ',' };
        let text = match (self.analysis(), curves) {
            (true, true) => profile::table(&self.shown.lines, &self.shown.labels.x, sep),
            (true, false) => self.shown.sheet.text(sep),
            (false, true) => profile::table(&self.lines, Self::axis_label(s.get()), sep),
            (false, false) => profile::peak_table(&self.lines, sep),
        };
        if copy {
            ctx.copy_text(text);
            self.say(if curves { "Curves copied" } else { "Results copied" }, false);
        } else {
            self.save_text(&s, &format!("{}{}", self.topic(), if curves { "_curves" } else { "_results" }), text);
        }
    }

    pub(super) fn done(&mut self, path: &std::path::Path, r: Result<(), String>) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match r {
            Ok(()) => self.say(format!("Saved {name}"), false),
            Err(e) => self.say(format!("{name} was not saved: {e}"), true),
        }
    }

    fn save_text(&mut self, s: &SeriesRef, what: &str, text: String) {
        if let Some(p) = self.ask(s, what, "Table", "csv") {
            // the mark at the start lets Excel read µ and R² correctly
            let r = std::fs::write(&p, format!("\u{feff}{text}")).map_err(|e| e.to_string());
            self.done(&p, r);
        }
    }

    /// Whether one of the analyses is open rather than the profile, so that its own numbers are saved.
    pub(super) fn analysis(&self) -> bool {
        self.settings.layout.bottom && matches!(self.settings.layout.tab, Tab::Compare | Tab::Beads | Tab::Unmixing)
    }

    pub(super) fn comparing(&self) -> bool {
        self.analysis() && self.settings.layout.tab == Tab::Compare
    }

    fn topic(&self) -> &'static str {
        match self.settings.layout.tab {
            Tab::Compare if self.analysis() => "_comparison",
            Tab::Beads if self.analysis() => "_beads",
            Tab::Unmixing if self.analysis() => "_unmixing",
            _ => "",
        }
    }

    pub(super) fn figure(&self, s: &SeriesRef) -> String {
        if self.comparing() {
            return self.comparison_figure();
        }
        if self.analysis() {
            return export::figure_svg(&self.shown.lines, &self.shown.labels, self.shown.sd, self.settings.dark_figure, (120.0, 80.0));
        }
        profile_figure(s, &self.lines, &self.settings)
    }

    pub(super) fn save_graph(&mut self, ext: &str) {
        let Some(s) = self.current() else { return };
        if let Some(p) = self.ask(&s, &format!("{}_graph", self.topic()), "Figure", ext) {
            let r = export::save_figure(&self.figure(&s), &p, 300.0);
            self.done(&p, r);
        }
    }

    pub(super) fn save_view(&mut self, ctx: &egui::Context) {
        let Some(s) = self.current() else { return };
        let look = self.looks[&s].clone();
        let series = s.get().clone();
        let xs = series.axis_values();
        let what = match self.view {
            View::Volume => "_3D".into(),
            View::All => "_all".into(),
            View::Band => "_combined".into(),
            View::Plane if series.planes() > 1 => format!("_{}", Self::plane_name(&series, &xs, look.k)),
            View::Unmixed => "_unmixed".into(),
            View::Plane => String::new(),
        };
        let Some(path) = self.ask(&s, &what, "Picture", "png") else { return };
        if matches!(self.view, View::Volume | View::All) {
            self.snapshot = Some(Snapshot { area: self.stage, path: Some(path) });
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            return;
        }
        // full resolution, from the data rather than the screen
        let r = self.render(&s, &look).and_then(|(rgba, w, h)| export::save_picture(rgba, w, h, series.pixel_um().filter(|_| self.settings.scale_bar), &path));
        self.done(&path, r);
    }

    pub(super) fn render(&self, s: &SeriesRef, look: &Look) -> Result<(Vec<u8>, usize, usize), String> {
        let series = s.get();
        let xs = series.axis_values();
        if self.view == View::Unmixed {
            let (rgb, w, h) = self.mixer.picture().ok_or("Nothing was unmixed yet")?;
            return Ok((rgb.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(), w, h));
        }
        if self.view == View::Band {
            let ch = look.channels.iter().position(|c| c.on).unwrap_or(0);
            let key = BandKey { series: s.clone(), ch, t: look.t, from: look.band.0, to: look.band.1, how: look.combine };
            return Ok(match data::band(&key) {
                BandImage::Rgb { w, h, data } => (data.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(), w, h),
                BandImage::Gray(p, range) => {
                    let mid = (xs[key.from] + xs[key.to]) / 2.0;
                    (export::colourise(&[(&p, lut::table(look.channels[ch].lut, mid), range)]), p.w, p.h)
                }
            });
        }
        merged(s, look, look.k, look.t, 1)
    }

    pub(super) fn save_stack(&mut self, ctx: &egui::Context) {
        let Some(s) = &self.current() else { return };
        let Some(path) = self.ask(s, "", "TIFF stack", "tif") else { return };
        let s = s.clone();
        self.begin("Exporting");
        let (tx, cancel, ctx) = (self.news.0.clone(), self.cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut last = Instant::now();
            let r = export::save_tiff(&s.file, s.idx, &path, |p| {
                if last.elapsed().as_millis() > 60 {
                    last = Instant::now();
                    let _ = tx.send(News::Progress(p));
                    ctx.request_repaint();
                }
                !cancel.load(Ordering::Relaxed)
            });
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let _ = tx.send(News::Saved(r.map(|()| format!("Saved {name}")).map_err(|e| if e == "Cancelled" { "Saving cancelled".into() } else { format!("{name} was not saved: {e}") })));
            ctx.request_repaint();
        });
    }

    pub(super) fn finish_snapshot(&mut self, ctx: &egui::Context) {
        if self.snapshot.is_none() {
            return;
        }
        let shot = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        let Some(image) = shot else { return };
        let snap = self.snapshot.take().unwrap();
        let part = image.region(&snap.area, Some(ctx.pixels_per_point()));
        match snap.path {
            None => {
                ctx.copy_image(part);
                self.say("Image copied", false);
            }
            Some(p) => {
                let [w, h] = part.size;
                let r = export::save_picture(part.pixels.iter().flat_map(|c| c.to_array()).collect(), w, h, None, &p);
                self.done(&p, r);
            }
        }
    }
}
