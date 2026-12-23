//! Unmixing in the window: the references, the maps in place of the image, and the dock with amounts and spectra.
use super::chart::{Cell, Hit, Row, Sheet, graph, labels, line, sheet};
use super::*;
use crate::math::fmt;
use crate::theme::Icon;
use crate::unmix::{self, Scan, Skip, Unmixed};
use eframe::egui::{DragValue, Stroke, Ui, vec2};

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct MixSettings {
    nonneg: bool,
    /// Pixels under this percentage of the brightest are left out.
    below: f64,
    /// So are those at the detector maximum, and those outside the regions.
    full: bool,
    inside: bool,
    /// Percentage of the pixels a reference is taken from.
    share: f64,
    /// How many spectra to look for.
    count: usize,
    /// Greatest angle for a class, in degrees; 0 for none.
    angle: f64,
}

impl Default for MixSettings {
    fn default() -> Self {
        MixSettings { nonneg: true, below: 0.0, full: false, inside: false, share: 25.0, count: 3, angle: 0.0 }
    }
}

#[derive(Clone)]
pub(super) struct Reference {
    name: String,
    x: Vec<f64>,
    y: Vec<f64>,
    color: [u8; 3],
    on: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Show {
    Overlay,
    Map(usize),
    Rest,
    Classes,
}

/// The amounts in one scan with the references they are for.
pub(super) struct Outcome {
    series: SeriesRef,
    ch: usize,
    t: usize,
    refs: Vec<(String, [u8; 3], Vec<f64>)>,
    amounts: Unmixed,
    classes: Vec<Option<u8>>,
}

type Loaded = (SeriesRef, usize, usize, Arc<Scan>);

/// What a background step hands back.
pub(super) enum Mixed {
    Done(Outcome),
    Found(Vec<(String, Vec<f64>, Vec<f64>)>),
    Note(String),
}

#[derive(Default)]
pub(super) struct Mixer {
    pub refs: Vec<Reference>,
    picked: Option<usize>,
    scan: Option<Loaded>,
    pub outcome: Option<Outcome>,
    show: Option<Show>,
    /// The picture on show, and what it was made from.
    pub tex: Option<Tex>,
    fresh: bool,
    pub pixel: Option<(usize, usize)>,
    note: String,
}

impl Mixer {
    fn showing(&self) -> Show {
        self.show.unwrap_or(Show::Overlay)
    }

    /// The picture on show as RGB.
    pub fn picture(&self) -> Option<(Vec<u8>, usize, usize)> {
        let o = self.outcome.as_ref()?;
        let (w, h) = o.series.get().size_px();
        let one = |m: &[f32], c: [u8; 3]| unmix::overlay(&[(m, c)]);
        let rgb = match self.showing() {
            Show::Overlay => unmix::overlay(&o.amounts.maps.iter().zip(&o.refs).map(|(m, r)| (m.as_slice(), r.1)).collect::<Vec<_>>()),
            Show::Map(i) => one(&o.amounts.maps[i], o.refs[i].1),
            Show::Rest => one(&o.amounts.rest, [255; 3]),
            Show::Classes => o.classes.iter().flat_map(|c| c.map_or([0; 3], |c| o.refs[c as usize].1)).collect(),
        };
        Some((rgb, w, h))
    }

    /// What the picture shows, for the corner of the image.
    pub fn legend(&self) -> Vec<(String, [u8; 3])> {
        let Some(o) = &self.outcome else { return vec![] };
        let to = |m: &[f32]| fmt(crate::beads::quantile(m, 0.998));
        match self.showing() {
            Show::Map(i) => vec![(format!("{}, 0 to {}", o.refs[i].0, to(&o.amounts.maps[i])), o.refs[i].1)],
            Show::Rest => vec![(format!("Not explained, 0 to {}", to(&o.amounts.rest)), [255; 3])],
            _ => o.refs.iter().map(|r| (r.0.clone(), r.1)).collect(),
        }
    }
}

const EMPTY: &str = "Split a lambda scan into the dyes it holds. Add a reference spectrum for each: draw a region on every pure dye and add the curves, load spectra from a table, or let the program look for them.";

impl App {
    /// The scan the unmixing is about: the series, channel and time point on show.
    fn mix_target(&self) -> Option<(SeriesRef, usize, usize)> {
        let s = self.current().filter(|s| s.get().kind() == Kind::Lambda)?;
        let look = &self.looks[&s];
        let ch = look.channels.iter().position(|c| c.on).unwrap_or(0);
        Some((s, ch, look.t))
    }

    pub(super) fn is_lambda(&self) -> bool {
        self.mix_target().is_some()
    }

    fn add_reference(&mut self, name: String, x: Vec<f64>, y: Vec<f64>) {
        let used: Vec<[u8; 3]> = self.mixer.refs.iter().map(|r| r.color).collect();
        let n = used.len();
        let color = theme::SERIES.into_iter().find(|c| !used.contains(c)).unwrap_or(theme::SERIES[n % theme::SERIES.len()]);
        self.mixer.refs.push(Reference { name, x, y, color, on: true });
        self.mixer.note.clear();
        self.open_tab(Tab::Unmixing);
    }

    pub(super) fn open_tab(&mut self, t: Tab) {
        (self.settings.layout.tab, self.settings.layout.bottom) = (t, true);
    }

    /// The curves of the profile as they were measured, without scaling or subtraction, as the pixels are not scaled either.
    pub(super) fn references_from_curves(&mut self) {
        let Some((s, ..)) = self.mix_target() else { return };
        for (label, _, key) in wanted_curves(&self.selected, &self.looks[&s]) {
            if let Some(c) = self.curves.get(&key).cloned() {
                self.add_reference(label, key.series.get().axis_values(), c.mean.clone());
            }
        }
        let look = &self.looks[&s];
        if let (Some(b), Background::Region) = (look.backdrop, self.settings.options.background)
            && let Some((_, ch, t)) = self.mix_target()
            && let Some(c) = self.curves.get(&CurveKey { series: s.clone(), ch, t, roi: Some(b) }).cloned() {
                self.add_reference("Background".into(), s.get().axis_values(), c.mean.clone());
            }
    }

    pub(super) fn references_from_files(&mut self) {
        let Some(files) = rfd::FileDialog::new().add_filter("Tables", &["csv", "txt", "tsv"]).set_title("Spectra: wavelength in the first column").pick_files() else { return };
        for f in files {
            self.references_from_file(&f);
        }
    }

    pub(super) fn references_from_file(&mut self, f: &std::path::Path) {
        let stem = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let got = std::fs::read(f).map(|b| unmix::read_spectra(&String::from_utf8_lossy(&b))).unwrap_or_default();
        if got.is_empty() {
            self.say(format!("{stem} holds no columns of wavelengths and intensities"), true);
        }
        let many = got.len() > 1;
        for (name, x, y) in got {
            self.add_reference(if many && !name.is_empty() { name } else { stem.clone() }, x, y);
        }
    }

    fn mix_job(&mut self, ctx: &egui::Context, name: &'static str, job: impl FnOnce(&Scan, &dyn Fn(f32) -> bool) -> Result<Mixed, String> + Send + 'static) {
        let Some((s, ch, t)) = self.mix_target() else { return };
        let have = self.mixer.scan.clone().filter(|l| (&l.0, l.1, l.2) == (&s, ch, t));
        self.begin(name);
        let (tx, cancel, ctx) = (self.news.0.clone(), self.cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let scan = have.unwrap_or_else(|| (s.clone(), ch, t, Arc::new(unmix::scan(&s, ch, t))));
            let step = |p: f32| {
                let _ = tx.send(News::Progress(p));
                ctx.request_repaint();
                !cancel.load(std::sync::atomic::Ordering::Relaxed)
            };
            let r = job(&scan.3, &step);
            let _ = tx.send(News::Mixed(scan, r));
            ctx.request_repaint();
        });
    }

    pub(super) fn mixed_arrived(&mut self, scan: Loaded, r: Result<Mixed, String>) {
        self.saving = None;
        self.mixer.scan = Some(scan);
        match r {
            Err(e) => {
                let stopped = e.contains("ancelled");
                self.say(e, !stopped)
            }
            Ok(Mixed::Note(t)) => self.mixer.note = t,
            Ok(Mixed::Found(v)) => v.into_iter().for_each(|(n, x, y)| self.add_reference(n, x, y)),
            Ok(Mixed::Done(o)) => {
                let still = matches!(self.mixer.show, Some(Show::Map(i)) if i < o.refs.len()) || matches!(self.mixer.show, Some(Show::Rest | Show::Classes));
                if !still {
                    self.mixer.show = None;
                }
                if self.current().as_ref() == Some(&o.series) {
                    self.view = View::Unmixed;
                }
                self.mixer.outcome = Some(o);
                self.mixer.fresh = true;
                self.open_tab(Tab::Unmixing);
            }
        }
    }

    fn skip(&self) -> Option<Skip> {
        let (s, ch, _) = self.mix_target()?;
        let (o, look) = (self.settings.mix, &self.looks[&s]);
        let region = look.regions.iter().find(|r| Some(r.id) == look.picked).or(look.regions.iter().find(|r| r.on));
        Some(Skip { below: o.below / 100.0, full: o.full.then(|| s.get().full_scale(ch)), roi: region.filter(|_| o.inside).map(|r| r.roi) })
    }

    /// The references in use on the wavelengths of the scan, each with a peak of 1.
    fn matrix(&self, s: &Series) -> Vec<(usize, Vec<f64>)> {
        let xs = s.axis_values();
        self.mixer.refs.iter().enumerate().filter(|r| r.1.on).map(|(i, r)| (i, unmix::unit_peak(&unmix::resample(&xs, &r.x, &r.y, s.band)))).collect()
    }

    pub(super) fn unmix(&mut self, ctx: &egui::Context) {
        let (Some((s, ch, t)), Some(skip)) = (self.mix_target(), self.skip()) else { return };
        let refs: Vec<_> = self.matrix(s.get()).into_iter().map(|(i, y)| (self.mixer.refs[i].name.clone(), self.mixer.refs[i].color, y)).collect();
        if let Some(r) = refs.iter().find(|r| r.2.iter().all(|v| *v == 0.0)) {
            return self.say(format!("{} has no signal at the wavelengths of this scan", r.0), true);
        }
        let o = self.settings.mix;
        self.mix_job(ctx, "Unmixing", move |scan, _| {
            let mask = unmix::mask(scan, &skip);
            if !mask.contains(&true) {
                return Err("Every pixel is left out. Change the options for unmixing.".into());
            }
            let m: Vec<Vec<f64>> = refs.iter().map(|r| r.2.clone()).collect();
            let amounts = unmix::unmix(scan, &m, o.nonneg, &mask)?;
            let classes = unmix::classify(scan, &m, &mask, (o.angle > 0.0).then_some(o.angle));
            Ok(Mixed::Done(Outcome { series: s, ch, t, refs, amounts, classes }))
        });
    }

    pub(super) fn references_brightest(&mut self, ctx: &egui::Context) {
        let share = self.settings.mix.share;
        let all: Vec<SeriesRef> = self.selected.iter().filter(|s| s.get().kind() == Kind::Lambda).cloned().collect();
        self.mix_job(ctx, "Measuring", move |here, _| {
            let mut out = vec![];
            for (i, s) in all.iter().enumerate() {
                // the first is the one in memory
                let other = (i > 0).then(|| unmix::scan(s, 0, 0));
                let (y, _) = unmix::brightest(other.as_ref().unwrap_or(here), share);
                out.push((format!("{}, brightest {} %", s.get().name, fmt(share)), s.get().axis_values(), y));
            }
            Ok(Mixed::Found(out))
        });
    }

    pub(super) fn find_spectra(&mut self, ctx: &egui::Context, refine: bool) {
        let (Some((s, ..)), Some(skip)) = (self.mix_target(), self.skip()) else { return };
        let n = self.settings.mix.count;
        let start: Vec<(String, Vec<f64>)> = self.matrix(s.get()).into_iter().map(|(i, y)| (self.mixer.refs[i].name.clone(), y)).collect();
        self.mix_job(ctx, "Looking for spectra", move |scan, step| {
            let mask = unmix::mask(scan, &skip);
            let xs = scan.xs.clone();
            let peak = |y: &[f64]| fmt(xs[(0..y.len()).max_by(|a, b| y[*a].total_cmp(&y[*b])).unwrap_or(0)]);
            let found = if refine && !start.is_empty() { start.iter().map(|s| s.1.clone()).collect() } else { unmix::purest(scan, n, &mask)? };
            let found = if refine { unmix::refine(scan, &found, &mask, step)? } else { found };
            let name = |i: usize, y: &[f64]| match start.get(i).filter(|_| refine) {
                Some(s) => format!("{}, refined", s.0),
                None => format!("Found, peak {} nm", peak(y)),
            };
            Ok(Mixed::Found(found.into_iter().enumerate().map(|(i, y)| (name(i, &y), xs.clone(), y)).collect()))
        });
    }

    pub(super) fn count_spectra(&mut self, ctx: &egui::Context) {
        let Some(skip) = self.skip() else { return };
        self.mix_job(ctx, "Counting", move |scan, _| {
            let (share, n) = unmix::components(scan, &unmix::mask(scan, &skip));
            let first: Vec<String> = share.iter().take(5).map(|v| format!("{} %", fmt((v * 1000.0).round() / 10.0))).collect();
            Ok(Mixed::Note(format!("{n} component{} hold 99 % of the variation between pixels (principal components: {}). A background that varies counts as one.", if n == 1 { "" } else { "s" }, first.join(", "))))
        });
    }

    pub(super) fn drop_references(&mut self) {
        self.mixer.refs.clear();
        self.mixer.picked = None;
        self.mixer.note.clear();
    }

    pub(super) fn exchange_unmixed(&mut self) {
        let here = self.mixer.outcome.as_ref().is_some_and(|o| self.current().as_ref() == Some(&o.series));
        if self.view == View::Unmixed && !here {
            self.view = View::Plane;
        }
        if std::mem::take(&mut self.mixer.fresh) {
            if let Some(t) = self.mixer.tex.take() {
                self.gpu.free(t.id);
            }
            self.mixer.tex = self.mixer.picture().map(|(rgb, w, h)| self.gpu.picture_rgb(w, h, &rgb));
        }
    }

    pub(super) fn save_maps(&mut self) {
        let Some(o) = &self.mixer.outcome else { return };
        let mut maps: Vec<(String, Vec<f32>)> = o.refs.iter().zip(&o.amounts.maps).map(|(r, m)| (r.0.clone(), m.clone())).collect();
        maps.push(("Not explained (RMS)".into(), o.amounts.rest.clone()));
        let s = o.series.clone();
        let Some(p) = self.ask(&s, "_unmixed", "TIFF stack", "tif") else { return };
        let r = crate::export::save_maps(&p, s.get().size_px(), &maps, s.get().pixel_um());
        self.done(&p, r);
    }

    pub(super) fn unmixing_panel(&mut self, ui: &mut Ui, s: &SeriesRef) {
        self.shown = Default::default();
        if s.get().kind() != Kind::Lambda {
            return self.empty(ui, "Unmixing needs a lambda scan. Select one in the explorer.", Action::ShowTab(Tab::Unmixing));
        }
        let ctx = ui.ctx().clone();
        let has = self.mixer.outcome.as_ref().is_some_and(|o| o.series == *s);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.menu_button("Add references", |ui| {
                    ui.set_min_width(280.0);
                    for a in [Action::RefCurves, Action::RefPixel, Action::RefFiles, Action::RefBrightest] {
                        self.item(ui, a);
                    }
                    let o = &mut self.settings.mix;
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        theme::number(ui, 200.0, DragValue::new(&mut o.share).range(0.5..=100.0).speed(0.2).max_decimals(1).prefix("Brightest ").suffix(" % of the pixels"));
                    });
                    ui.separator();
                    self.item(ui, Action::RefFind);
                    self.item(ui, Action::RefRefine);
                    self.item(ui, Action::RefCount);
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        theme::number(ui, 200.0, DragValue::new(&mut self.settings.mix.count).range(1..=12).speed(0.05).prefix("Look for ").suffix(" spectra"));
                    });
                    ui.separator();
                    self.item(ui, Action::RefClear);
                });
                ui.menu_button("Options", |ui| {
                    ui.set_min_width(280.0);
                    let o = &mut self.settings.mix;
                    ui.checkbox(&mut o.nonneg, "No negative amounts");
                    ui.checkbox(&mut o.full, "Leave out pixels at the detector maximum");
                    ui.checkbox(&mut o.inside, "Only inside the selected region");
                    ui.horizontal(|ui| {
                        ui.label("Leave out pixels below");
                        theme::number(ui, 64.0, DragValue::new(&mut o.below).range(0.0..=50.0).speed(0.1).max_decimals(1).suffix(" %")).on_hover_text("Share of the brightest pixels, by the sum over all wavelengths");
                    });
                    ui.horizontal(|ui| {
                        ui.label("Classes: greatest angle");
                        theme::number(ui, 64.0, DragValue::new(&mut o.angle).range(0.0..=90.0).speed(0.2).max_decimals(0).suffix("°")).on_hover_text("Pixels whose spectrum is further from every reference stay without a class. 0 for no limit.");
                    });
                });
                self.word(ui, Action::Unmix);
                if has {
                    theme::gap(ui);
                    let o = self.mixer.outcome.as_ref().unwrap();
                    let mut options = vec![(Show::Overlay, "Overlay".to_string())];
                    options.extend(o.refs.iter().enumerate().map(|(i, r)| (Show::Map(i), r.0.clone())));
                    options.extend([(Show::Rest, "Not explained".into()), (Show::Classes, "Nearest reference".into())]);
                    let options: Vec<(Show, &str)> = options.iter().map(|o| (o.0, o.1.as_str())).collect();
                    let mut show = self.mixer.showing();
                    ui.label("Show");
                    ui.allocate_ui(vec2(180.0, theme::CONTROL), |ui| {
                        if theme::pick(ui, "unmixed map", &mut show, &options) {
                            self.mixer.show = Some(show);
                            self.mixer.fresh = true;
                            self.view = View::Unmixed;
                        }
                    });
                    self.word(ui, Action::SaveMaps);
                }
                if let Some(i) = self.mixer.picked.filter(|i| *i < self.mixer.refs.len()) {
                    theme::gap(ui);
                    ui.add_sized(vec2(170.0, theme::CONTROL), egui::TextEdit::singleline(&mut self.mixer.refs[i].name).vertical_align(egui::Align::Center)).on_hover_text("Name of the reference");
                    if theme::icon_button(ui, Icon::Trash, false, "Remove this reference").clicked() {
                        self.mixer.refs.remove(i);
                        self.mixer.picked = None;
                    }
                }
            });
        });
        if self.mixer.refs.is_empty() {
            let text = if self.mixer.note.is_empty() { EMPTY.to_string() } else { self.mixer.note.clone() };
            return self.empty(ui, &text, Action::RefCurves);
        }
        let matrix = self.matrix(s.get());
        let mut close = None;
        let near: Vec<f64> = (0..matrix.len())
            .map(|a| {
                let other = (0..matrix.len()).filter(|b| *b != a).map(|b| (unmix::angle(&matrix[a].1, &matrix[b].1), b)).min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((v, b)) = other
                    && v < 10.0 && close.as_ref().is_none_or(|c: &(f64, usize, usize)| v < c.0) {
                        close = Some((v, matrix[a].0, matrix[b].0));
                    }
                other.map_or(f64::NAN, |o| o.0)
            })
            .collect();
        let outcome = self.mixer.outcome.as_ref().filter(|o| o.series == *s);
        let sums: Vec<f64> = outcome.map_or(vec![], |o| o.amounts.maps.iter().map(|m| m.iter().map(|v| *v as f64).sum()).collect());
        let all: f64 = sums.iter().sum();
        let rows = self.mixer.refs.iter().enumerate().map(|(i, r)| {
            let nan = f64::NAN;
            let at = matrix.iter().position(|m| m.0 == i);
            // the result keeps the references it was made with
            let k = outcome.and_then(|o| o.refs.iter().position(|q| q.0 == r.name && q.1 == r.color));
            let peak = (0..r.y.len()).max_by(|a, b| r.y[*a].total_cmp(&r.y[*b])).map_or(nan, |k| r.x[k]);
            let n = outcome.map_or(nan, |o| o.amounts.fitted as f64);
            Row { cells: vec![Cell::Text(r.name.clone()), Cell::Num(k.map_or(nan, |k| sums[k] / all * 100.0)), Cell::Num(k.map_or(nan, |k| sums[k] / n)), Cell::Num(peak), Cell::Num(at.map_or(nan, |a| near[a]))], color: Some(theme::rgb(r.color)), on: Some(r.on) }
        });
        self.shown.sheet = Sheet { head: ["Reference", "Share (%)", "Mean amount", "Peak (nm)", "Angle to nearest (°)"].map(String::from).to_vec(), rows: rows.collect() };
        let note = if let Some((v, a, b)) = close {
            let bad = if v < 5.0 { "cannot be told apart" } else { "are hard to tell apart" };
            format!("{} and {} {bad}: their spectra differ by only {v:.0}°.", self.mixer.refs[a].name, self.mixer.refs[b].name)
        } else if !self.mixer.note.is_empty() {
            self.mixer.note.clone()
        } else if let Some(o) = outcome {
            let part = o.amounts.fitted as f64 / (s.get().size_px().0 * s.get().size_px().1) as f64;
            let place = if self.mix_target().is_some_and(|t| (t.1, t.2) != (o.ch, o.t)) { " Made from another channel or time point." } else { "" };
            format!("R² {:.4}{}. Amounts are in units of a reference with a peak of 1.{place}", o.amounts.r2, if part < 1.0 { format!(", {:.0} % of the pixels fitted", part * 100.0) } else { String::new() })
        } else {
            "Click a pixel of the image to see its spectrum split into the references.".into()
        };
        egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 0, bottom: 3 }).show(ui, |ui| theme::hint(ui, note));
        let area = self.rest(ui);
        let (left, right) = area.split_left_right_at_fraction(if area.width() > 620.0 { 0.42 } else { 1.0 });
        let picked = self.mixer.picked;
        match ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| sheet(ui, "unmixing", &self.shown.sheet, &mut self.mix_sort, picked)).inner {
            Some(Hit::Row(i)) => self.mixer.picked = if picked == Some(i) { None } else { Some(i) },
            Some(Hit::Switch(i)) => self.mixer.refs[i].on ^= true,
            None => {}
        }
        let xs = s.get().axis_values();
        let spectra: Vec<Line> = matrix.iter().map(|(i, y)| line(self.mixer.refs[*i].name.clone(), self.mixer.refs[*i].color, xs.clone(), y.clone())).collect();
        let names = labels(Self::axis_label(s.get()), "Reference / peak");
        let target = self.mix_target();
        let read = self.mixer.scan.as_ref().is_some_and(|l| target.as_ref().is_some_and(|t| (&l.0, l.1, l.2) == (&t.0, t.1, t.2)));
        if self.mixer.pixel.is_some() && !read && self.saving.is_none() {
            // the spectra of all pixels are read once
            self.mix_job(&ctx, "Reading", |_, _| Ok(Mixed::Note(String::new())));
        }
        let pixel = self.mixer.pixel.zip(self.mixer.scan.as_ref().filter(|_| read));
        let pixel = pixel.filter(|p| p.0.0 < p.1.3.w && p.0.1 < p.1.3.h).map(|((x, y), l)| {
            let v = l.3.around(x, y);
            let m: Vec<Vec<f64>> = matrix.iter().map(|m| m.1.clone()).collect();
            let mut out = vec![line(format!("Pixel {x}, {y}"), [232; 3], xs.clone(), v.clone())];
            if !m.is_empty() && m.len() <= xs.len() {
                let (c, sum) = unmix::fit(&v, &m, self.settings.mix.nonneg);
                out.extend(matrix.iter().zip(&c).map(|((i, y), c)| line(self.mixer.refs[*i].name.clone(), self.mixer.refs[*i].color, xs.clone(), y.iter().map(|v| v * c).collect())));
                out.push(Line { derived: true, ..line("Sum", [232; 3], xs.clone(), sum) });
            }
            (out, labels(Self::axis_label(s.get()), "Intensity, 3 × 3 pixels"))
        });
        (self.shown.lines, self.shown.labels) = pixel.clone().unwrap_or((spectra.clone(), names.clone()));
        if right.width() > 200.0 {
            let (a, b) = right.split_left_right_at_fraction(if pixel.is_some() { 0.5 } else { 1.0 });
            graph(ui, a, &spectra, &names, false, None, &mut self.probe);
            if let Some((lines, names)) = pixel {
                graph(ui, b, &lines, &names, false, None, &mut self.probe);
            }
        }
    }

    /// The names of what is laid over each other, and the pixel whose spectrum is shown.
    pub(super) fn paint_unmixed(&self, p: &egui::Painter, area: egui::Rect, screen: &dyn Fn(Vec2) -> Pos2) {
        if self.view == View::Unmixed {
            for (i, (name, c)) in self.mixer.legend().iter().enumerate() {
                let r = theme::on_image(p, area.min + vec2(24.0, 6.0 + 20.0 * i as f32), egui::Align2::LEFT_TOP, name, theme::BODY);
                p.rect_filled(egui::Rect::from_center_size(egui::pos2(area.left() + 12.0, r.center().y), vec2(9.0, 9.0)), 0.0, theme::rgb(*c));
            }
        }
        if let Some((x, y)) = self.mixer.pixel.filter(|_| self.settings.layout.tab == Tab::Unmixing) {
            let c = screen(vec2(x as f32 + 0.5, y as f32 + 0.5));
            for (w, color) in [(3.5_f32, Color32::from_black_alpha(160)), (1.5, Color32::WHITE)] {
                for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
                    p.line_segment([c + d * 4.0, c + d * 11.0], Stroke::new(w, color));
                }
            }
        }
    }

    pub(super) fn reference_from_pixel(&mut self) {
        let (Some((x, y)), Some(l)) = (self.mixer.pixel, &self.mixer.scan) else { return };
        let (v, xs) = (l.3.around(x, y), l.3.xs.clone());
        self.add_reference(format!("Pixel {x}, {y}"), xs, v);
    }
}
