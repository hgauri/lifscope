//! Beads in the window: finding and following them, and the dock with what was measured in them.
use super::chart::{Cell, Hit, Row, Sheet, graph, labels, line, sheet};
use super::*;
use crate::beads::{self, Beads, Measured, Rings, Search};
use crate::diffusion;
use crate::math::fmt;
use eframe::egui::{DragValue, Rect, Stroke, Ui, vec2};
use rayon::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum Part {
    Table,
    Intensity,
    Radial,
    Diffusion,
}

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct BeadSettings {
    pub part: Part,
    /// The channel that shows the outlines; None picks the one with the clearest.
    outline: Option<usize>,
    /// Find the usual size first instead of using `size`.
    auto_size: bool,
    /// Smallest and largest diameter in pixels.
    size: (f64, f64),
    /// Share of a circle that must show an edge, in percent. A low share finds more.
    edge: f64,
    cut: bool,
    /// How much of the radius is measured, in percent.
    share: f64,
    /// Divide by the first value.
    relative: bool,
    rings: usize,
    /// Reach of the radial profile in bead radii.
    far: f64,
    /// Rings through time rather than the profile at one time.
    through: bool,
    at: [f64; 3],
    surface: f64,
    fit_to: f64,
}

impl Default for BeadSettings {
    fn default() -> Self {
        let fit = diffusion::Options::default();
        BeadSettings { part: Part::Table, outline: None, auto_size: true, size: (20.0, 60.0), edge: 45.0, cut: false, share: 85.0, relative: false, rings: 30, far: 1.0, through: false, at: [0.1, 0.5, 0.9], surface: fit.surface, fit_to: fit.fit_to }
    }
}

impl BeadSettings {
    /// Smallest and largest diameter in pixels.
    #[cfg(any(debug_assertions, feature = "script"))]
    pub fn set_size(&mut self, from: f64, to: f64) {
        (self.auto_size, self.size) = (false, (from, to));
    }
}

/// The beads of one series and what was chosen for them.
pub(super) struct Set {
    /// Tells apart what was measured before and after the beads changed.
    id: u64,
    pub beads: Arc<Beads>,
    pub on: Vec<bool>,
    pub picked: Option<usize>,
    /// The planes that are averaged and fitted.
    range: (usize, usize),
    ch: usize,
}

impl Set {
    /// The bead under a point of the image, in pixels.
    pub fn under(&self, k: usize, at: Pos2) -> Option<usize> {
        let b = &self.beads;
        (0..b.found.len()).find(|i| b.at(*i, k).is_some_and(|[x, y, r]| (at.x as f64 - x).hypot(at.y as f64 - y) <= r))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum What {
    /// Thousandths of the radius.
    Disc { share: u32 },
    Rings { n: usize, far: u32 },
    Fits { from: usize, to: usize, surface: u32, fit_to: u32 },
}

#[derive(Clone)]
pub(super) struct Key {
    id: u64,
    ch: usize,
    what: What,
    series: SeriesRef,
    beads: Arc<Beads>,
}

impl Key {
    fn same(&self) -> (u64, usize, What) {
        (self.id, self.ch, self.what)
    }
}

impl PartialEq for Key {
    fn eq(&self, o: &Key) -> bool {
        self.same() == o.same()
    }
}

impl Eq for Key {}

impl Hash for Key {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.same().hash(h);
    }
}

pub(super) enum Value {
    Disc(Measured),
    Rings(Vec<Vec<Vec<f64>>>),
    Fits(Vec<Option<diffusion::Fit>>),
}

fn thousandths(v: f64) -> u32 {
    (v * 1000.0).round() as u32
}

pub(super) fn make(k: &Key) -> Value {
    let real = |v: u32| v as f64 / 1000.0;
    match k.what {
        What::Disc { share } => Value::Disc(beads::measure(&k.series, &k.beads, k.ch, real(share))),
        What::Rings { n, far } => Value::Rings(beads::radial(&k.series, &k.beads, k.ch, Rings { n, far: real(far) })),
        What::Fits { from, to, surface, fit_to } => {
            let o = diffusion::Options { surface: real(surface), fit_to: real(fit_to), ..Default::default() };
            let how = Rings { n: o.rings, far: 1.0 };
            let (data, times) = (beads::radial(&k.series, &k.beads, k.ch, how), k.series.get().axis_values());
            Value::Fits(data.par_iter().map(|d| diffusion::analyse(&times[from..=to], &d[from..=to], &how.axis(), &o)).collect())
        }
    }
}

/// How many have an edge around most of their circle.
fn sure(v: &[beads::Circle]) -> usize {
    v.iter().filter(|c| c.score >= 0.8).count()
}

const EMPTY: &str = "Find round beads, droplets or cells in the image shown, follow them through time and measure them.";

impl App {
    pub(super) fn bead_color(i: usize) -> [u8; 3] {
        theme::SERIES[i % theme::SERIES.len()]
    }

    /// Looks for beads in the plane shown, in every channel that is switched on, and keeps the channel with the clearest ones.
    pub(super) fn find_beads(&mut self, ctx: &egui::Context) {
        let Some(s) = self.current() else { return };
        let (o, look) = (self.settings.beads, &self.looks[&s]);
        let how = Search { radii: (!o.auto_size).then_some((o.size.0 / 2.0, o.size.1.max(o.size.0) / 2.0)), coverage: o.edge / 100.0, cut: o.cut };
        let (k, t) = (look.k, look.t);
        // the outlines are often clearest in transmitted light, so channels that are switched off count too
        let chans: Vec<usize> = (0..look.channels.len()).filter(|c| o.outline.filter(|c| *c < look.channels.len()).is_none_or(|x| x == *c)).collect();
        // in a time series the outlines should last: a dye that comes in changes them
        let n = s.get().planes();
        let judge = if s.get().kind() == Kind::Time { vec![n / 2, n - 1] } else { vec![] };
        self.begin("Finding beads");
        let (tx, ctx) = (self.news.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            let best = chans
                .into_iter()
                .map(|ch| {
                    let found = beads::detect(&beads::image(&s, ch, k, t), &how);
                                        let later: usize = judge.iter().map(|k| sure(&beads::detect(&beads::image(&s, ch, *k, t), &how))).sum();
                    let clear = found.iter().map(|c| c.score).sum::<f64>();
                    (if found.is_empty() { 0 } else { sure(&found) + later }, found.len(), clear, ch, found)
                })
                .max_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(a.2.total_cmp(&b.2)));
            let r = match best {
                Some((_, n, _, ch, mut found)) if n > 0 => {
                    beads::reading_order(&mut found);
                    Ok(Beads { ch, k, t, found, tracks: None })
                }
                _ => Err("No beads found. Set their size, or lower the edge needed.".into()),
            };
            let _ = tx.send(News::Beads(s, r));
            ctx.request_repaint();
        });
    }

    pub(super) fn follow_beads(&mut self, ctx: &egui::Context) {
        let Some(s) = self.current() else { return };
        let Some(set) = self.beads.get(&s) else { return };
        let b = set.beads.clone();
        self.begin("Following beads");
        let (tx, cancel, ctx) = (self.news.0.clone(), self.cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let (n, done) = (s.get().planes(), AtomicUsize::new(0));
            let tell = std::sync::Mutex::new(tx.clone());
            let step = || {
                let k = done.fetch_add(1, Ordering::Relaxed);
                if k.is_multiple_of(4) {
                    let _ = tell.lock().unwrap().send(News::Progress(k as f32 / n as f32));
                    ctx.request_repaint();
                }
                !cancel.load(Ordering::Relaxed)
            };
            let r = beads::track(|k| beads::image(&s, b.ch, k, b.t), n, &b.found, b.k, step);
            let r = r.map(|t| Beads { tracks: Some(t), ..(*b).clone() }).ok_or_else(|| "Following cancelled".to_string());
            let _ = tx.send(News::Beads(s, r));
            ctx.request_repaint();
        });
    }

    pub(super) fn beads_arrived(&mut self, s: SeriesRef, r: Result<Beads, String>) {
        self.saving = None;
        let b = match r {
            Ok(b) => b,
            Err(e) => return self.say(e, false),
        };
        self.arrivals += 1;
        let n = b.found.len();
        let count = format!("{n} bead{}", if n == 1 { "" } else { "s" });
        if b.tracks.is_some() {
            let whole = (0..n).filter(|i| b.followed(*i, 0..=s.get().planes() - 1) == Some(1.0)).count();
            self.say(format!("Followed {count}, {whole} of them through the whole series"), false);
        } else {
            let clear = sure(&b.found);
            let doubt = if 2 * clear < n { format!(", but only {clear} with a clear outline") } else { String::new() };
            self.say(format!("Found {count} in {}{doubt}", channel_name(s.get(), b.ch)), false);
        }
        let old = self.beads.remove(&s).filter(|_| b.tracks.is_some());
        let (range, last) = ((0, s.get().planes() - 1), s.get().channels.len() - 1);
        let look = &self.looks[&s];
        // the dye is in the first channel on show, whichever channel shows the outlines
        let ch = look.channels.iter().position(|c| c.on).unwrap_or(0).min(last);
        let set = Set { id: self.arrivals, on: vec![true; n], picked: None, range, ch, beads: Arc::new(b) };
        let set = match old {
            Some(o) => Set { on: o.on, picked: o.picked, range: o.range, ch: o.ch, ..set },
            None => set,
        };
        self.beads.insert(s, set);
        (self.settings.layout.tab, self.settings.layout.bottom) = (Tab::Beads, true);
    }

    /// Something measured, if it is there; if not, it is asked for.
    fn bead_value(&mut self, s: &SeriesRef, ch: usize, what: What) -> Option<Arc<Value>> {
        let set = &self.beads[s];
        let key = Key { id: set.id, ch, what, series: s.clone(), beads: set.beads.clone() };
        let v = self.bead_values.get(&key).cloned();
        if v.is_none() {
            self.bead_wanted.push(key);
        }
        v
    }

    pub(super) fn exchange_beads(&mut self) {
        for (k, v) in self.bead_worker.take() {
            if self.bead_values.len() > 60 {
                self.bead_values.clear();
            }
            self.bead_values.insert(k, Arc::new(v));
        }
        let have = &self.bead_values;
        self.bead_worker.want(std::mem::take(&mut self.bead_wanted).into_iter().filter(|k| !have.contains_key(k)).collect());
    }

    pub(super) fn paint_beads(&self, p: &egui::Painter, s: &SeriesRef, k: usize, screen: &dyn Fn(Vec2) -> Pos2, scale: f32, small: bool) {
        let Some(set) = self.beads.get(s) else { return };
        for i in 0..set.beads.found.len() {
            let Some([x, y, r]) = set.beads.at(i, k) else { continue };
            let (c, r) = (screen(vec2(x as f32, y as f32)), r as f32 * scale);
            let picked = set.picked == Some(i);
            let color = if set.on[i] { theme::rgb(Self::bead_color(i)) } else { theme::DIM };
            let wide = if picked && !small { 2.5_f32 } else { 1.5 };
            p.circle_stroke(c, r, Stroke::new(wide + 2.0, Color32::from_black_alpha(130)));
            p.circle_stroke(c, r, Stroke::new(wide, if picked { Color32::WHITE } else { color }));
            if !small && r > 9.0 {
                theme::on_image(p, c, egui::Align2::CENTER_CENTER, &(i + 1).to_string(), if r > 16.0 { 12.0 } else { 10.0 });
            }
        }
    }

    pub(super) fn bead_settings(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let (unit, per) = s.get().pixel_um().map_or((" px", 1.0), |p| (" µm", p));
        let o = &mut self.settings.beads;
        if s.get().channels.len() > 1 {
            theme::row(ui, "Outlines in", |ui| outline(ui, s, o));
        }
        theme::row(ui, "Diameter", |ui| theme::pick(ui, "bead size", &mut o.auto_size, &[(true, "Find by itself"), (false, "Set a range")]));
        if !o.auto_size {
            theme::row(ui, "", |ui| {
                let w = (ui.available_width() - 6.0) / 2.0;
                bead_size(ui, s, o, w);
            });
        }
        theme::row(ui, "Edge needed", |ui| theme::number(ui, 80.0, DragValue::new(&mut o.edge).range(20.0..=90.0).speed(0.3).max_decimals(0).suffix(" %")))
            .on_hover_text("How much of a bead's outline must show an edge. Lower finds more beads and more mistakes.");
        ui.checkbox(&mut o.cut, "Beads cut by the image edge");
        ui.horizontal(|ui| {
            self.word(ui, Action::FindBeads);
            if s.get().kind() == Kind::Time {
                self.word(ui, Action::FollowBeads);
            }
            if self.beads.contains_key(s) {
                self.word(ui, Action::ClearBeads);
            }
        });
        let Some(set) = self.beads.get(s) else { return };
        let mut d: Vec<f64> = set.beads.found.iter().zip(&set.on).filter(|b| *b.1).map(|b| 2.0 * b.0.r * per).collect();
        if !d.is_empty() {
            d.sort_by(f64::total_cmp);
            theme::hint(ui, format!("{} beads, diameter {} to {}{unit}, median {}", d.len(), fmt(d[0]), fmt(d[d.len() - 1]), fmt(d[d.len() / 2])));
        }
    }

    pub(super) fn beads_panel(&mut self, ui: &mut Ui, s: &SeriesRef) {
        self.shown = Default::default();
        if !self.beads.contains_key(s) {
            return self.empty(ui, EMPTY, Action::FindBeads);
        }
        let series = s.get().clone();
        let (time, n) = (series.kind() == Kind::Time, series.planes());
        egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let mut parts = vec![(Part::Table, "Table"), (Part::Intensity, "Intensity"), (Part::Radial, "Radial profile")];
                if n == 1 {
                    parts.remove(1);
                }
                if time {
                    parts.push((Part::Diffusion, "Diffusion"));
                }
                let o = &mut self.settings.beads;
                if !parts.iter().any(|p| p.0 == o.part) {
                    o.part = Part::Table;
                }
                theme::words(ui, &mut o.part, &parts);
                theme::gap(ui);
                let set = self.beads.get_mut(s).unwrap();
                if series.channels.len() > 1 && o.part != Part::Table {
                    let names: Vec<String> = (0..series.channels.len()).map(|c| channel_name(&series, c)).collect();
                    let options: Vec<(usize, &str)> = names.iter().map(String::as_str).enumerate().collect();
                    ui.allocate_ui(vec2(130.0, theme::CONTROL), |ui| theme::pick(ui, "bead channel", &mut set.ch, &options));
                }
                if o.part == Part::Table || o.part == Part::Intensity {
                    theme::number(ui, 118.0, DragValue::new(&mut o.share).range(30.0..=100.0).speed(0.3).max_decimals(0).prefix("Inner ").suffix(" % of R")).on_hover_text("How much of the bead's radius is measured. Less keeps clear of the blurred edge.");
                }
                if (o.part == Part::Intensity && time) || o.part == Part::Radial && time {
                    ui.checkbox(&mut o.relative, "F / F₀").on_hover_text("Divide by the first value of the range");
                }
                if o.part == Part::Radial {
                    if n > 1 {
                        ui.checkbox(&mut o.through, if time { "Through time at" } else { "Along the series at" });
                        if o.through {
                            for v in &mut o.at {
                                theme::number(ui, 48.0, DragValue::new(v).range(0.0..=o.far).speed(0.005).max_decimals(2));
                            }
                            ui.label("R");
                        }
                    }
                    theme::number(ui, 84.0, DragValue::new(&mut o.rings).range(5..=200).speed(0.2).suffix(" rings"));
                    theme::number(ui, 80.0, DragValue::new(&mut o.far).range(0.5..=5.0).speed(0.01).max_decimals(1).prefix("to ").suffix(" R")).on_hover_text("How far out from the centre; 1 is the edge of the bead");
                }
                if o.part == Part::Diffusion {
                    theme::number(ui, 118.0, DragValue::new(&mut o.surface).range(0.5..=0.98).speed(0.002).max_decimals(2).prefix("Surface at ").suffix(" R")).on_hover_text("The ring taken as the dye concentration at the surface. Keep it inside the blurred edge.");
                    theme::number(ui, 96.0, DragValue::new(&mut o.fit_to).range(0.3..=0.97).speed(0.002).max_decimals(2).prefix("Fit to ").suffix(" R")).on_hover_text("Model and data are compared out to here");
                }
                if n > 1 && (time || o.part == Part::Table) {
                    theme::gap(ui);
                    let (mut a, mut b) = (set.range.0 + 1, set.range.1 + 1);
                    let what = if time { "Frames " } else { "Planes " };
                    // the two stay together when the row wraps
                    ui.allocate_ui(vec2(156.0, theme::CONTROL), |ui| {
                        ui.horizontal(|ui| {
                            theme::number(ui, 92.0, DragValue::new(&mut a).range(1..=b).speed(0.2).prefix(what)).on_hover_text("The first frame used. For diffusion this is time 0: the frame where the dye arrives.");
                            theme::number(ui, 58.0, DragValue::new(&mut b).range(a..=n).speed(0.2).prefix("to "));
                        });
                    });
                    set.range = (a - 1, b - 1);
                }
            });
        });
        self.doubt(ui, s);
        match self.settings.beads.part {
            Part::Table => self.bead_table(ui, s),
            Part::Intensity => self.bead_curves(ui, s),
            Part::Radial => self.bead_radial(ui, s),
            Part::Diffusion => self.bead_diffusion(ui, s),
        }
    }

    /// Circles found where nothing has a clear outline are guesses: say so for as long as they are there, with the way out.
    fn doubt(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let found = &self.beads[s].beads.found;
        let (clear, n) = (sure(found), found.len());
        if 2 * clear >= n {
            return;
        }
        egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 0, bottom: 4 }).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(egui::RichText::new(theme::Icon::TriangleAlert.glyph()).font(theme::icon_font(14.0)).color(theme::ERROR));
                ui.label(format!("Only {clear} of {n} circles have a clear outline. Check them on the image, or change the diameter or the outline channel."));
                let o = &mut self.settings.beads;
                if bead_size(ui, s, o, 104.0) {
                    o.auto_size = false;
                }
                if s.get().channels.len() > 1 {
                    ui.allocate_ui(vec2(130.0, theme::CONTROL), |ui| outline(ui, s, o));
                }
                self.word(ui, Action::FindBeads);
            });
        });
    }

    fn bead_hit(&mut self, s: &SeriesRef, hit: Option<Hit>, rows: &[usize]) {
        let set = self.beads.get_mut(s).unwrap();
        match hit {
            Some(Hit::Row(i)) => set.picked = if set.picked == Some(rows[i]) { None } else { Some(rows[i]) },
            Some(Hit::Switch(i)) => set.on[rows[i]] ^= true,
            None => {}
        }
    }

    fn bead_table(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let series = s.get().clone();
        let what = What::Disc { share: thousandths(self.settings.beads.share / 100.0) };
        let nc = series.channels.len();
        let values: Vec<_> = (0..nc).map(|c| self.bead_value(s, c, what)).collect();
        let set = &self.beads[s];
        let (b, (from, to)) = (&set.beads, set.range);
        let (unit, per) = series.pixel_um().map_or(("px", 1.0), |p| ("µm", p));
        let mut head: Vec<String> = vec!["Bead".into(), format!("X ({unit})"), format!("Y ({unit})"), format!("Diameter ({unit})"), "Followed (%)".into()];
        for c in 0..nc {
            let name = if nc > 1 { format!("{} ", channel_name(&series, c)) } else { String::new() };
            head.extend([format!("{name}mean"), format!("{name}SD"), format!("{name}change (%)")]);
        }
        let rows = (0..b.found.len())
            .map(|i| {
                let c = b.at(i, from).or(b.at(i, b.k)).unwrap_or([f64::NAN; 3]);
                let mut cells = vec![Cell::Text(format!("Bead {}", i + 1)), Cell::Num(c[0] * per), Cell::Num(c[1] * per), Cell::Num(2.0 * b.radius(i, from).0 * per), Cell::Num(b.followed(i, from..=to).map_or(f64::NAN, |f| f * 100.0))];
                for v in &values {
                    let (mean, sd, change) = match v.as_deref() {
                        Some(Value::Disc(m)) => {
                            let good = |v: &[f64]| v[from..=to].iter().copied().filter(|v| v.is_finite()).collect::<Vec<_>>();
                            let (v, w) = (good(&m.mean[i]), good(&m.sd[i]));
                            let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
                            // the last three against the first three
                            let change = if v.len() > 1 { let e = v.len().min(3); (avg(&v[v.len() - e..]) / avg(&v[..e]) - 1.0) * 100.0 } else { f64::NAN };
                            (avg(&v), avg(&w), change)
                        }
                        _ => (f64::NAN, f64::NAN, f64::NAN),
                    };
                    cells.extend([mean, sd, change].map(Cell::Num));
                }
                Row { cells, color: Some(theme::rgb(Self::bead_color(i))), on: Some(set.on[i]) }
            })
            .collect();
        let all: Vec<usize> = (0..b.found.len()).collect();
        self.shown.sheet = Sheet { head, rows };
        let picked = set.picked;
        let hit = sheet(ui, "beads", &self.shown.sheet, &mut self.bead_sort, picked);
        self.bead_hit(s, hit, &all);
    }

    /// Seconds from the start of the range in a time series, otherwise the axis as it is.
    fn bead_axis(&self, s: &SeriesRef) -> (Vec<f64>, String, f64) {
        let (xs, from) = (s.get().axis_values(), self.beads[s].range.0);
        if s.get().kind() == Kind::Time && s.get().unit() == "s" {
            let t0 = xs[from];
            let name = if from > 0 { format!("Time from frame {} (s)", from + 1) } else { "Time (s)".into() };
            return (xs.iter().map(|x| x - t0).collect(), name, t0);
        }
        (xs, Self::axis_label(s.get()).into(), 0.0)
    }

    fn bead_curves(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let o = self.settings.beads;
        let ch = self.beads[s].ch;
        let v = self.bead_value(s, ch, What::Disc { share: thousandths(o.share / 100.0) });
        let Some(Value::Disc(m)) = v.as_deref() else { return self.waiting(ui) };
        let (xs, name, t0) = self.bead_axis(s);
        let set = &self.beads[s];
        let time = s.get().kind() == Kind::Time;
        let r = if time { set.range } else { (0, xs.len() - 1) };
        let curve = |i: usize| {
            let y = m.mean[i][r.0..=r.1].to_vec();
            let base = y.iter().copied().find(|v| v.is_finite()).filter(|_| o.relative && time).unwrap_or(1.0);
            y.iter().map(|v| v / base).collect::<Vec<f64>>()
        };
        let x = xs[r.0..=r.1].to_vec();
        let used: Vec<usize> = (0..m.mean.len()).filter(|i| set.on[*i]).collect();
        // one bead, a few by name, or the mean with every single one faint behind it
        let mut lines: Vec<Line> = match set.picked {
            Some(i) => vec![line(format!("Bead {}", i + 1), Self::bead_color(i), x.clone(), curve(i))],
            None => used.iter().map(|i| line(format!("Bead {}", i + 1), Self::bead_color(*i), x.clone(), curve(*i))).collect(),
        };
        if let Some(i) = set.picked {
            let sd = m.sd[i][r.0..=r.1].to_vec();
            lines[0].sd = if o.relative && time { vec![] } else { sd };
        } else if used.len() > 1 {
            lines.push(mean_of(&lines, x));
        }
        let y = if o.relative && time { "F / F₀" } else { "Mean intensity" };
        self.shown.labels = labels(name, y);
        self.shown.sd = true;
        self.shown.lines = lines;
        let here = xs[self.looks[s].k];
        // on screen the single curves need no names once there are many
        let mut seen = self.shown.lines.clone();
        if set.picked.is_none() && used.len() > 6 {
            let n = seen.len() - 1;
            seen[..n].iter_mut().for_each(|l| l.label.clear());
        }
        let area = self.rest(ui);
        if let Some(v) = graph(ui, area, &seen, &self.shown.labels, true, Some(here), &mut self.probe) {
            self.go_to(s, v + t0);
        }
    }

    fn bead_radial(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let o = self.settings.beads;
        let ch = self.beads[s].ch;
        let v = self.bead_value(s, ch, What::Rings { n: o.rings, far: thousandths(o.far) });
        let Some(Value::Rings(all)) = v.as_deref() else { return self.waiting(ui) };
        let set = &self.beads[s];
        let time = s.get().kind() == Kind::Time;
        let (from, to) = if time { set.range } else { (0, s.get().planes() - 1) };
        let rings = Rings { n: o.rings, far: o.far }.axis();
        let used: Vec<usize> = match set.picked {
            Some(i) => vec![i],
            None => (0..all.len()).filter(|i| set.on[*i]).collect(),
        };
        if used.is_empty() {
            return self.empty(ui, "Every bead is left out.", Action::ShowTab(Tab::Beads));
        }
        let relative = o.relative && time;
        let value = |i: usize, k: usize, j: usize| {
            let v = all[i][k][j];
            if relative { v / all[i][from..=to].iter().map(|r| r[j]).find(|v| v.is_finite()).unwrap_or(f64::NAN) } else { v }
        };
        let who = set.picked.map_or(format!("Mean of {} beads", used.len()), |i| format!("Bead {}", i + 1));
        let y = if relative { "F / F₀" } else { "Mean intensity" };
        let (xs, name, t0) = self.bead_axis(s);
        let k = self.looks[s].k;
        self.shown.sd = used.len() > 1;
        let area;
        if o.through && to > from {
            let nearest: BTreeSet<usize> = o.at.iter().map(|v| ((v / o.far * o.rings as f64) as usize).min(o.rings - 1)).collect();
            self.shown.lines = nearest
                .into_iter()
                .enumerate()
                .map(|(c, j)| {
                    let single: Vec<Line> = used.iter().map(|i| line("", [0; 3], xs[from..=to].to_vec(), (from..=to).map(|k| value(*i, k, j)).collect())).collect();
                    let mut l = mean_of(&single, xs[from..=to].to_vec());
                    (l.label, l.color) = (format!("{who}, r = {} R", fmt((rings[j] * 100.0).round() / 100.0)), theme::SERIES[c]);
                    if used.len() == 1 {
                        l.sd.clear();
                    }
                    l
                })
                .collect();
            self.shown.labels = labels(name, y);
            area = self.rest(ui);
            if let Some(v) = graph(ui, area, &self.shown.lines, &self.shown.labels, true, Some(xs[k]), &mut self.probe) {
                self.go_to(s, v + t0);
            }
            return;
        }
        let single: Vec<Line> = used.iter().map(|i| line("", [0; 3], rings.clone(), (0..o.rings).map(|j| value(*i, k, j)).collect())).collect();
        let mut l = mean_of(&single, rings.clone());
        let place = Self::plane_name(s.get(), &s.get().axis_values(), k);
        let there = single.iter().filter(|l| l.y.iter().any(|v| v.is_finite())).count();
        let who = if used.len() > 1 { format!("Mean of {there} beads") } else { who };
        l.label = if place.is_empty() { who } else { format!("{who}, {place}") };
        l.color = set.picked.map_or([232; 3], Self::bead_color);
        if used.len() == 1 {
            l.sd.clear();
        }
        self.shown.lines = vec![l];
        // every plane is one row, for a map of intensity over radius and time
        self.shown.sheet = Sheet {
            head: std::iter::once(Self::axis_label(s.get()).to_string()).chain(rings.iter().map(|r| format!("r/R = {}", fmt(*r)))).collect(),
            rows: (from..=to)
                .map(|k| {
                    let mean = |j: usize| {
                        let v: Vec<f64> = used.iter().map(|i| value(*i, k, j)).filter(|v| v.is_finite()).collect();
                        v.iter().sum::<f64>() / v.len() as f64
                    };
                    Row { cells: std::iter::once(xs[k]).chain((0..o.rings).map(mean)).map(Cell::Num).collect(), color: None, on: None }
                })
                .collect(),
        };
        self.shown.labels = labels("Distance from the centre / R", y);
        area = self.rest(ui);
        // the edge of the bead
        graph(ui, area, &self.shown.lines, &self.shown.labels, true, (o.far > 1.0).then_some(1.0), &mut self.probe);
    }

    fn bead_diffusion(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let o = self.settings.beads;
        let series = s.get().clone();
        let set = &self.beads[s];
        let (ch, (from, to)) = (set.ch, set.range);
        if series.unit() != "s" {
            return self.empty(ui, "The file holds no times, so no diffusion coefficient can be worked out.", Action::ShowTab(Tab::Beads));
        }
        if set.beads.tracks.is_none() {
            return self.empty(ui, "Follow the beads through time first.", Action::FollowBeads);
        }
        if to - from < 9 {
            return self.empty(ui, "At least ten frames are needed.", Action::ShowTab(Tab::Beads));
        }
        let v = self.bead_value(s, ch, What::Fits { from, to, surface: thousandths(o.surface), fit_to: thousandths(o.fit_to) });
        let Some(Value::Fits(fits)) = v.as_deref() else { return self.waiting(ui) };
        let set = &self.beads[s];
        let (unit, per) = series.pixel_um().map_or(("px", 1.0), |p| ("µm", p));
        // µm²/s and 10⁻⁸ cm²/s are the same number
        let d_unit = if unit == "µm" { "µm²/s" } else { "px²/s" };
        let d = |i: usize, k: f64| k * (set.beads.radius(i, from).0 * per).powi(2);
        let head = ["Bead".into(), format!("D profile fit ({d_unit})"), "R² profile".into(), "Reliable".into(), format!("D uptake curve ({d_unit})"), "R² curve".into(), format!("D half-time ({d_unit})"), "t½ (s)".into(), format!("Radius ({unit})"), "Fills".into(), "Surface scale".into()];
        let mut ids = vec![];
        let mut rows = vec![];
        for (i, f) in fits.iter().enumerate() {
            let Some(f) = f else { continue };
            let yes = |b: bool| Cell::from(if b { "Yes" } else { "No" });
            let name = Cell::Text(format!("Bead {}", i + 1));
            let nums = [d(i, f.k_curve), f.r2_curve, d(i, f.k_half), f.t_half, set.beads.radius(i, from).0 * per].map(Cell::Num);
            let cells = [name, Cell::Num(d(i, f.k_profile)), Cell::Num(f.r2_profile), yes(f.reliable)].into_iter().chain(nums).chain([yes(f.fills), Cell::Num(f.scale)]).collect();
            ids.push(i);
            rows.push(Row { cells, color: Some(theme::rgb(Self::bead_color(i))), on: Some(set.on[i]) });
        }
        let good: Vec<f64> = ids.iter().filter(|i| set.on[**i] && fits[**i].as_ref().is_some_and(|f| f.reliable)).map(|i| d(*i, fits[*i].as_ref().unwrap().k_profile)).collect();
        let fills = ids.iter().filter(|i| set.on[**i] && fits[**i].as_ref().is_some_and(|f| f.fills)).count();
        let note = if !good.is_empty() {
            let mean = good.iter().sum::<f64>() / good.len() as f64;
            let sd = (good.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / good.len() as f64).sqrt();
            let same = if unit == "µm" { " (the same number in 1e-8 cm²/s)" } else { "" };
            format!("D from the profile fits of {} beads: median {}, mean ± SD {} ± {} {d_unit}{same}. Dye entering a sphere (Crank), time 0 at frame {}.", good.len(), fmt(crate::beads::median(good.clone())), fmt(mean), fmt(sd), from + 1)
        } else if fills > 0 {
            format!("{fills} beads fill, but no fit is reliable (R² below {}). Check the first frame, the surface and the fit distance.", diffusion::RELIABLE)
        } else {
            "No bead fills in this range. Start at the frame where the dye arrives.".into()
        };
        self.shown.sheet = Sheet { head: head.to_vec(), rows };
        let fitted = |i: &usize| fits[*i].as_ref().is_some_and(|f| f.fills);
        let best = || ids.iter().copied().filter(|i| fitted(i)).max_by(|a, b| fits[*a].as_ref().unwrap().r2_profile.total_cmp(&fits[*b].as_ref().unwrap().r2_profile));
        let shown = set.picked.filter(fitted).or_else(best);
        let picked = shown.and_then(|i| ids.iter().position(|j| *j == i));
        egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 0, bottom: 3 }).show(ui, |ui| theme::hint(ui, note));
        let area = self.rest(ui);
        let (left, right) = area.split_left_right_at_fraction(if shown.is_some() && area.width() > 620.0 { 0.42 } else { 1.0 });
        let hit = ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| sheet(ui, "diffusion", &self.shown.sheet, &mut self.fit_sort, picked)).inner;
        if let Some(i) = shown {
            let f = fits[i].as_ref().unwrap();
            let bead = format!("Bead {}", i + 1);
            let full: Vec<f64> = {
                // the model's filling, by the same weights and to the same distance as the data
                let w: Vec<f64> = f.x.iter().map(|x| x * x).collect();
                let sum = |r: &[f64]| r.iter().zip(&w).map(|(v, w)| v * w).sum::<f64>();
                let (v0, n) = (sum(&f.data[0]), f.data.len());
                let end = f.data[n - 5..].iter().map(|r| sum(r)).sum::<f64>() / 5.0 - v0;
                f.model.iter().map(|r| (sum(r) - v0) / end).collect()
            };
            let mut lines = vec![line(bead, Self::bead_color(i), f.t.clone(), f.filled.clone()), line("Uptake curve", [200; 3], f.t.clone(), f.curve.clone()), line("Profile fit", if i % 8 == 1 { theme::SERIES[0] } else { theme::SERIES[1] }, f.t.clone(), full)];
            lines[1..].iter_mut().for_each(|l| l.derived = true);
            self.shown.lines = lines;
            self.shown.labels = labels("Time (s)", "Share filled");
            if right.width() > 200.0 {
                let (a, b) = right.split_left_right_at_fraction(0.5);
                graph(ui, a, &self.shown.lines, &self.shown.labels, false, Some(f.t_half), &mut self.probe);
                let n = f.t.len() - 1;
                let mut lines = vec![];
                for (c, k) in [0, n / 5, n / 2, n].into_iter().enumerate() {
                    lines.push(line(format!("{} s", fmt(f.t[k])), theme::SERIES[c], f.x.clone(), f.data[k].clone()));
                    lines.push(line("", theme::SERIES[c], f.x.clone(), f.model[k].clone()));
                    lines.last_mut().unwrap().derived = true;
                }
                graph(ui, b, &lines, &labels("Distance from the centre / R", "Intensity (fit dashed)"), false, None, &mut self.probe);
            }
        }
        self.bead_hit(s, hit, &ids);
    }

    fn go_to(&mut self, s: &SeriesRef, x: f64) {
        let xs = s.get().axis_values();
        let k = (0..xs.len()).min_by(|a, b| (xs[*a] - x).abs().total_cmp(&(xs[*b] - x).abs())).unwrap_or(0);
        let l = self.look(s);
        (l.k, l.chosen) = (k, true);
    }

    pub(super) fn rest(&self, ui: &mut Ui) -> Rect {
        let r = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(r);
        r
    }

    pub(super) fn waiting(&self, ui: &mut Ui) {
        let r = self.rest(ui);
        ui.put(Rect::from_center_size(r.center(), vec2(28.0, 28.0)), egui::Spinner::new());
    }

    /// An empty dock says what it is for and offers the step that fills it.
    pub(super) fn empty(&mut self, ui: &mut Ui, text: &str, a: Action) {
        let r = self.rest(ui);
        ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink(14.0)), |ui| {
            theme::hint(ui, text);
            ui.add_space(6.0);
            if !matches!(a, Action::ShowTab(_)) {
                self.word(ui, a);
            }
        });
    }
}

fn outline(ui: &mut Ui, s: &SeriesRef, o: &mut BeadSettings) {
    let names: Vec<String> = (0..s.get().channels.len()).map(|c| channel_name(s.get(), c)).collect();
    // a choice made in a file with more channels
    o.outline = o.outline.filter(|c| *c < names.len());
    let options: Vec<(Option<usize>, &str)> = std::iter::once((None, "Clearest channel")).chain(names.iter().enumerate().map(|(i, n)| (Some(i), n.as_str()))).collect();
    theme::pick(ui, "outline channel", &mut o.outline, &options);
}

/// Smallest and largest diameter to look for; true when one was changed.
fn bead_size(ui: &mut Ui, s: &SeriesRef, o: &mut BeadSettings, width: f32) -> bool {
    let (unit, per) = s.get().pixel_um().map_or((" px", 1.0), |p| (" µm", p));
    let (w, h) = s.get().size_px();
    let mut changed = false;
    for (v, name) in [(&mut o.size.0, "From  "), (&mut o.size.1, "To  ")] {
        let mut shown = *v * per;
        if theme::number(ui, width, DragValue::new(&mut shown).range(4.0 * per..=w.max(h) as f64 * per).speed(per * 0.5).max_decimals(1).prefix(name).suffix(unit)).changed() {
            *v = shown / per;
            changed = true;
        }
    }
    changed
}

/// Mean and SD of curves on the same axis, leaving out gaps.
pub(super) fn mean_of(lines: &[Line], x: Vec<f64>) -> Line {
    let (mut y, mut sd) = (vec![], vec![]);
    for k in 0..x.len() {
        let v: Vec<f64> = lines.iter().map(|l| l.y[k]).filter(|v| v.is_finite()).collect();
        let m = v.iter().sum::<f64>() / v.len() as f64;
        y.push(m);
        sd.push((v.iter().map(|v| (v - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt());
    }
    Line { sd, ..line(format!("Mean of {}", lines.len()), [232; 3], x, y) }
}
