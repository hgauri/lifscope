//! The window: files on the left, the image with its profile below in the middle, settings on the right.
mod action;
mod batch;
mod beads;
mod chart;
mod comparing;
mod dock;
mod files;
mod graph;
mod nav;
mod save;
mod shell;
mod side;
mod stage;
mod unmixing;

use crate::data::{self, BandImage, BandKey, Combine, Curve, CurveKey, Hist, Plane, PlaneKey, Roi, SeriesRef, Shape, Volume, VolumeKey, Worker};
use crate::gpu::{Camera, Gpu, Tex, VolumeTex, unit};
use crate::lif::{Kind, Lif, Series};
use crate::profile::{self, Background, Compare, Fit, Line, Options, Scale};
use crate::{lut, theme};
use action::Action;
use shell::PANELS;
use eframe::egui::{self, Color32, Key, Modifiers, Pos2, Vec2};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum View {
    Plane,
    All,
    Band,
    Volume,
    /// The amounts of the references after unmixing.
    Unmixed,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tool {
    Rect,
    Ellipse,
    Hand,
}

/// What the dock below the image shows.
#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tab {
    Profile,
    Results,
    Compare,
    Beads,
    Unmixing,
    Messages,
}

#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    Shortcuts,
    About,
    Licenses,
    /// Many series, or a movie of one.
    Export,
}

/// Which docks are open; their sizes are kept by egui.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Layout {
    left: bool,
    right: bool,
    bottom: bool,
    tab: Tab,
}

impl Default for Layout {
    fn default() -> Self {
        Layout { left: true, right: true, bottom: true, tab: Tab::Profile }
    }
}

/// Regions as they were before each change, for undo.
#[derive(Clone, Default)]
struct Marks {
    regions: Vec<Region>,
    backdrop: Option<Roi>,
}

impl Marks {
    /// Switching a region on or off is not a change worth undoing.
    fn same(&self, o: &Marks) -> bool {
        self.backdrop == o.backdrop && self.regions.len() == o.regions.len() && self.regions.iter().zip(&o.regions).all(|(a, b)| (a.id, a.roi) == (b.id, b.roi))
    }
}

#[derive(Default)]
struct History {
    now: Marks,
    undo: Vec<Marks>,
    redo: Vec<Marks>,
}

#[derive(Clone)]
struct Channel {
    on: bool,
    lut: usize,
    lo: f32,
    hi: f32,
    /// Follow the data until the range is set by hand.
    auto: bool,
}

#[derive(Clone)]
struct Region {
    id: usize,
    roi: Roi,
    on: bool,
}

/// What was set by hand in a series, for the next time its file is opened.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Kept {
    file: PathBuf,
    series: String,
    size: (usize, usize),
    regions: Vec<(usize, Roi)>,
    backdrop: Option<Roi>,
    /// Range of every channel that does not follow the data.
    ranges: Vec<Option<(f32, f32)>>,
}

impl Kept {
    fn of(s: &SeriesRef, l: &Look) -> Kept {
        let regions = l.regions.iter().map(|r| (r.id, r.roi)).collect();
        // photographs always have their full range
        let ranges = l.channels.iter().map(|c| (!c.auto && c.lut < lut::PHOTO).then_some((c.lo, c.hi))).collect();
        Kept { file: s.file.path.clone(), series: s.get().path.clone(), size: s.get().size_px(), regions, backdrop: l.backdrop, ranges }
    }

    fn is(&self, s: &SeriesRef) -> bool {
        self.file == s.file.path && self.series == s.get().path && self.size == s.get().size_px()
    }

    fn worth(&self) -> bool {
        !self.regions.is_empty() || self.backdrop.is_some() || self.ranges.iter().any(|r| r.is_some())
    }
}

/// How many series are remembered.
const KEPT: usize = 500;

/// How a series was left, so that coming back to it changes nothing.
#[derive(Clone)]
struct Look {
    k: usize,
    t: usize,
    /// Until a plane is chosen, the brightest one is shown.
    chosen: bool,
    channels: Vec<Channel>,
    regions: Vec<Region>,
    picked: Option<usize>,
    backdrop: Option<Roi>,
    band: (usize, usize),
    combine: Combine,
    /// The channel shown alone, and which ones were on before.
    solo: Option<(usize, Vec<bool>)>,
}

impl Look {
    fn new(s: &Series) -> Look {
        let n = s.planes();
        // a lambda scan is shown in the colour of its light, everything else as set at the microscope
        let lut = |c: usize| if s.kind() == Kind::Lambda && s.channels.len() == 1 { lut::WAVELENGTH } else { lut::from_leica(&s.channels[c].lut) };
        // transmitted light would wash the fluorescence out: it starts switched off
        let light = |c: usize| !s.channels[c].detector.as_ref().is_some_and(|d| d.to_lowercase().contains("trans"));
        let measured = s.channels.iter().any(|c| c.window.is_some());
        let mut on: Vec<bool> = (0..s.channels.len()).map(|c| c < 4 && if measured { s.channels[c].window.is_some() } else { light(c) }).collect();
        if !on.contains(&true) {
            on[0] = true;
        }
        let channels = (0..s.channels.len())
            // a photograph is shown as it is
            .map(|c| Channel { on: on[c], lut: lut(c), lo: 0.0, hi: s.full_scale(c) as f32, auto: lut(c) < lut::PHOTO })
            .collect();
        Look { k: 0, t: 0, chosen: false, channels, regions: vec![], picked: None, backdrop: None, band: (n / 4, (n / 2).max(n / 4)), combine: Combine::Mean, solo: None }
    }

    fn color(&self, id: usize) -> [u8; 3] {
        theme::SERIES[(id - 1) % theme::SERIES.len()]
    }
}

/// Small pictures of every plane, one texture array per channel.
struct Thumbs {
    series: SeriesRef,
    t: usize,
    /// Every how many planes there is a picture, and how much each is reduced.
    every: usize,
    reduce: usize,
    tex: Vec<Tex>,
    loaded: Vec<bool>,
    ever: Vec<bool>,
    range: Vec<Option<(f32, f32)>>,
}

impl Thumbs {
    fn layers(&self) -> usize {
        self.series.get().planes().div_ceil(self.every)
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Settings {
    /// Keep the files opened, and what was set in them, for the next time.
    remember: bool,
    recent: Vec<PathBuf>,
    tool: Tool,
    options: Options,
    scale_bar: bool,
    dark_figure: bool,
    ions: BTreeSet<usize>,
    fps: f32,
    repeat: bool,
    volume: VolumeSettings,
    beads: beads::BeadSettings,
    mix: unmixing::MixSettings,
    compare: comparing::CompareSettings,
    export: batch::ExportSettings,
    layout: Layout,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq)]
#[serde(default)]
struct VolumeSettings {
    mode: i32,
    depth: bool,
    map: usize,
    density: f32,
    threshold: f32,
    fov: f32,
    frame: bool,
    axes: bool,
}

impl Default for VolumeSettings {
    fn default() -> Self {
        VolumeSettings { mode: 0, depth: false, map: lut::TURBO, density: 20.0, threshold: 0.4, fov: 0.0, frame: true, axes: true }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            remember: true,
            recent: vec![],
            tool: Tool::Rect,
            options: Options::default(),
            scale_bar: true,
            dark_figure: false,
            ions: BTreeSet::new(),
            fps: 10.0,
            repeat: true,
            volume: VolumeSettings::default(),
            beads: Default::default(),
            mix: Default::default(),
            compare: Default::default(),
            export: Default::default(),
            layout: Layout::default(),
        }
    }
}

enum News {
    Opened(PathBuf, Result<Lif, String>),
    /// What a folder holds: the files to open, and how many images were left out next to them.
    Folder(PathBuf, Vec<PathBuf>, usize),
    Saved(Result<String, String>),
    Progress(f32),
    Beads(SeriesRef, Result<crate::beads::Beads, String>),
    Mixed((SeriesRef, usize, usize, Arc<crate::unmix::Scan>), Result<unmixing::Mixed, String>),
}

enum Drag {
    New { shape: Shape, from: Pos2, backdrop: bool },
    Move { id: usize, roi: Roi, from: Pos2 },
    Corner { id: usize, fixed: Pos2, shape: Shape },
    Pan,
}

struct Message {
    text: String,
    error: bool,
    at: Instant,
}

pub struct App {
    settings: Settings,
    files: Vec<Arc<Lif>>,
    folded: HashSet<PathBuf>,
    opening: usize,
    filter: String,
    kinds: Option<Kind>,
    focus_filter: bool,
    /// The first is the one shown; the others only add their curves.
    selected: Vec<SeriesRef>,
    looks: HashMap<SeriesRef, Look>,
    reference: Option<SeriesRef>,
    view: View,
    zoom: f32,
    centre: Option<Vec2>,
    drag: Option<(Drag, usize)>,
    playing: Option<Instant>,
    /// Playing runs through the time points rather than the planes.
    play_time: bool,
    /// Points per image pixel when the image just fits.
    fit_scale: f32,
    gpu: Gpu,
    thumbs: Option<Thumbs>,
    thumb_worker: Worker<PlaneKey, Plane>,
    planes: Vec<(PlaneKey, Tex, Hist)>,
    plane_worker: Worker<PlaneKey, (Plane, Hist)>,
    curves: HashMap<CurveKey, Arc<Curve>>,
    curve_worker: Worker<CurveKey, Curve>,
    band: Option<(BandKey, Tex, Option<(f32, f32)>)>,
    band_worker: Worker<BandKey, BandImage>,
    volume: Option<(VolumeKey, VolumeTex)>,
    volume_worker: Worker<VolumeKey, Volume>,
    camera: Camera,
    beads: HashMap<SeriesRef, beads::Set>,
    bead_values: HashMap<beads::Key, Arc<beads::Value>>,
    bead_worker: Worker<beads::Key, beads::Value>,
    bead_wanted: Vec<beads::Key>,
    bead_sort: Option<(usize, bool)>,
    mixer: unmixing::Mixer,
    mix_sort: Option<(usize, bool)>,
    fit_sort: Option<(usize, bool)>,
    /// What the open analysis shows.
    shown: chart::Shown,
    clip: (f32, f32),
    spin: bool,
    moved: Option<Instant>,
    lines: Vec<Line>,
    /// Where the numbers of each line come from.
    sources: Vec<CurveKey>,
    compared: comparing::Compared,
    lines_made_from: u64,
    arrivals: u64,
    news: (Sender<News>, Receiver<News>),
    /// The long job under way: how far it is, and what it is called.
    saving: Option<f32>,
    job: &'static str,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    /// Everything said so far, and the error to be read now.
    log: Vec<Message>,
    alert: Option<String>,
    /// What lies under the pointer, for the status bar.
    probe: Option<String>,
    history: HashMap<SeriesRef, History>,
    /// From earlier, the latest last.
    kept: Vec<Kept>,
    /// Files whose regions are not to be kept, because the history was cleared while they were open.
    forgotten: HashSet<PathBuf>,
    /// Series whose damage was reported.
    told: HashSet<SeriesRef>,
    dialog: Option<Dialog>,
    asked: batch::Asked,
    full: bool,
    /// Column and direction the results are sorted by.
    sort: Option<(usize, bool)>,
    /// Where the image was painted, and whether to save or copy that part of the next frame.
    stage: egui::Rect,
    snapshot: Option<save::Snapshot>,
    #[cfg(any(debug_assertions, feature = "script"))]
    demo: Option<crate::demo::Demo>,
}

const THUMB_BUDGET: usize = 192 << 20;
const PLANE_BUDGET: usize = 128 << 20;

impl App {
    pub fn new(cc: &eframe::CreationContext, paths: Vec<PathBuf>) -> Result<App, String> {
        theme::install(&cc.egui_ctx);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false); // these keys zoom the image
        let gl = cc.gl.clone().ok_or("No OpenGL graphics available")?;
        let gpu = Gpu::new(gl).map_err(|e| format!("The graphics driver refused the image shaders (OpenGL 3.3 is needed): {e}"))?;
        let settings = cc.storage.and_then(|s| eframe::get_value(s, "settings")).unwrap_or_default();
        let ctx = cc.egui_ctx.clone();
        let wake = move || ctx.request_repaint();
        let mut app = App {
            settings,
            files: vec![],
            folded: HashSet::new(),
            opening: 0,
            filter: String::new(),
            kinds: None,
            focus_filter: false,
            selected: vec![],
            looks: HashMap::new(),
            reference: None,
            view: View::Plane,
            zoom: 1.0,
            centre: None,
            drag: None,
            playing: None,
            play_time: false,
            fit_scale: 1.0,
            gpu,
            thumbs: None,
            thumb_worker: Worker::new(3, wake.clone(), data::plane),
            planes: vec![],
            plane_worker: Worker::new(2, wake.clone(), data::measured),
            curves: HashMap::new(),
            curve_worker: Worker::new(1, wake.clone(), data::curve),
            band: None,
            band_worker: Worker::new(1, wake.clone(), data::band),
            volume: None,
            volume_worker: Worker::new(1, wake.clone(), data::volume),
            camera: Camera::default(),
            clip: (0.0, 1.0),
            spin: false,
            moved: None,
            lines: vec![],
            sources: vec![],
            compared: Default::default(),
            lines_made_from: 0,
            arrivals: 0,
            news: channel(),
            saving: None,
            job: "",
            beads: HashMap::new(),
            bead_values: HashMap::new(),
            bead_worker: Worker::new(1, wake.clone(), beads::make),
            bead_wanted: vec![],
            bead_sort: None,
            mixer: Default::default(),
            mix_sort: None,
            fit_sort: None,
            shown: Default::default(),
            cancel: Default::default(),
            log: vec![],
            alert: None,
            probe: None,
            history: HashMap::new(),
            kept: cc.storage.and_then(|s| eframe::get_value(s, "kept")).unwrap_or_default(),
            forgotten: HashSet::new(),
            told: HashSet::new(),
            dialog: None,
            asked: Default::default(),
            full: false,
            sort: None,
            stage: egui::Rect::NOTHING,
            snapshot: None,
            #[cfg(any(debug_assertions, feature = "script"))]
            demo: crate::demo::Demo::from_env(),
        };
        app.open(paths, &cc.egui_ctx);
        Ok(app)
    }

    fn current(&self) -> Option<SeriesRef> {
        self.selected.first().cloned()
    }

    fn look(&mut self, s: &SeriesRef) -> &mut Look {
        if !self.looks.contains_key(s) {
            let l = self.begin_look(s);
            self.looks.insert(s.clone(), l);
        }
        self.looks.get_mut(s).unwrap()
    }

    /// How a series is first shown: with the regions and ranges it had the last time.
    fn begin_look(&self, s: &SeriesRef) -> Look {
        let mut l = Look::new(s.get());
        if let Some(k) = self.kept.iter().rev().find(|k| k.is(s)) {
            l.regions = k.regions.iter().map(|(id, roi)| Region { id: *id, roi: *roi, on: true }).collect();
            l.backdrop = k.backdrop;
            for (c, r) in l.channels.iter_mut().zip(&k.ranges) {
                if let Some(r) = r {
                    (c.auto, c.lo, c.hi) = (false, r.0, r.1);
                }
            }
        }
        l
    }

    /// Writes down what was set by hand so far.
    fn keep(&mut self) {
        if !self.settings.remember {
            return;
        }
        for (s, l) in self.looks.iter().filter(|(s, _)| !self.forgotten.contains(&s.file.path)) {
            self.kept.retain(|k| !k.is(s));
            let k = Kept::of(s, l);
            if k.worth() {
                self.kept.push(k);
            }
        }
        let extra = self.kept.len().saturating_sub(KEPT);
        self.kept.drain(..extra);
    }

    /// Announces a long job; its progress and a way to stop it show in the status bar.
    fn begin(&mut self, name: &'static str) {
        self.cancel.store(false, std::sync::atomic::Ordering::Relaxed);
        (self.saving, self.job) = (Some(0.0), name);
    }

    fn say(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        if error {
            self.alert = Some(text.clone());
        }
        self.log.push(Message { text, error, at: Instant::now() });
        if self.log.len() > 200 {
            self.log.remove(0);
        }
    }

    /// Keep the regions as they are now once nothing is being dragged.
    fn remember(&mut self, s: &SeriesRef) {
        if self.drag.is_some() {
            return;
        }
        let l = &self.looks[s];
        let now = Marks { regions: l.regions.clone(), backdrop: l.backdrop };
        // regions from the last time are where undoing ends
        let h = self.history.entry(s.clone()).or_insert_with(|| History { now: now.clone(), ..Default::default() });
        if !h.now.same(&now) {
            h.undo.push(std::mem::replace(&mut h.now, now));
            h.redo.clear();
        }
    }

    fn go_back(&mut self, s: &SeriesRef, undo: bool) {
        let Some(h) = self.history.get_mut(s) else { return };
        let (from, to) = if undo { (&mut h.undo, &mut h.redo) } else { (&mut h.redo, &mut h.undo) };
        let Some(m) = from.pop() else { return };
        to.push(std::mem::replace(&mut h.now, m.clone()));
        let l = self.look(s);
        (l.regions, l.backdrop, l.picked) = (m.regions, m.backdrop, None);
    }

    fn select(&mut self, s: SeriesRef, add: bool) {
        if add && !self.selected.is_empty() {
            match self.selected.iter().position(|x| *x == s) {
                Some(i) if self.selected.len() > 1 => drop(self.selected.remove(i)),
                Some(_) => {}
                None => self.selected.push(s),
            }
        } else if self.selected.first() != Some(&s) || self.selected.len() > 1 {
            self.selected = vec![s];
        }
        self.after_select();
    }

    fn after_select(&mut self) {
        self.playing = None;
        self.drag = None;
        let Some(s) = self.current() else { return };
        self.look(&s);
        let kind = s.get().kind();
        if (self.view == View::Volume && kind != Kind::Stack) || (self.view == View::Band && s.get().planes() == 1) || (self.view == View::All && s.get().planes() * s.get().channels.len() == 1) {
            self.view = View::Plane;
        }
        if self.thumbs.as_ref().is_none_or(|t| t.series != s) {
            self.zoom = 1.0;
            self.centre = None;
            self.camera = Camera { fov: self.settings.volume.fov, ..Camera::default() };
            self.clip = (0.0, 1.0);
        }
    }

    /// Take in what the workers finished and tell them what is still missing.
    fn exchange(&mut self) {
        let news: Vec<News> = self.news.1.try_iter().collect();
        for n in news {
            match n {
                News::Opened(path, Ok(f)) => {
                    self.opening -= 1;
                    let f = Arc::new(f);
                    for w in &f.warnings {
                        self.say(format!("{}: {w}", f.file_name()), true);
                    }
                    if f.series.is_empty() && f.warnings.is_empty() {
                        self.say(format!("{} holds no images", f.file_name()), true);
                    }
                    let first = f.series.iter().position(|s| s.kind() == Kind::Lambda).unwrap_or(0);
                    let at = self.files.partition_point(|g| crate::lif::natural_key(&g.path.to_string_lossy()) < crate::lif::natural_key(&path.to_string_lossy()));
                    self.files.insert(at, f.clone());
                    if self.selected.is_empty() && !f.series.is_empty() {
                        self.select(SeriesRef { file: f, idx: first }, false);
                    }
                }
                News::Opened(path, Err(e)) => {
                    self.opening -= 1;
                    self.say(format!("{}: {e}", path.file_name().unwrap_or_default().to_string_lossy()), true);
                }
                News::Folder(path, found, left) => {
                    self.opening -= 1;
                    if found.is_empty() {
                        self.say(format!("No .lif files, .czi files or images in {}", path.display()), true);
                    } else if left > 0 {
                        self.say(format!("Opened the microscope files in {}. The folder also has {left} image files; drop them on the window to open them.", files::name_of(&path)), false);
                    }
                    self.load(crate::pictures::groups(found));
                }
                News::Progress(p) => self.saving = self.saving.and(Some(p)),
                News::Beads(s, r) => self.beads_arrived(s, r),
                News::Mixed(l, r) => self.mixed_arrived(l, r),
                News::Saved(r) => {
                    self.saving = None;
                    match r {
                        Ok(t) => self.say(t, false),
                        Err(e) => self.say(e, true),
                    }
                }
            }
        }
        self.exchange_beads();
        self.exchange_unmixed();
        for (k, v) in self.curve_worker.take() {
            self.curves.insert(k, Arc::new(v));
            self.arrivals += 1;
        }
        let Some(s) = self.current() else {
            self.lines.clear();
            return;
        };
        self.exchange_thumbs(&s);
        self.exchange_planes(&s);
        self.exchange_band(&s);
        if self.view == View::Volume {
            let key = VolumeKey { series: s.clone(), t: self.looks[&s].t };
            for (k, v) in self.volume_worker.take() {
                if k == key {
                    if let Some((_, old)) = self.volume.take() {
                        self.gpu.free_volume(old);
                    }
                    self.volume = Some((k, self.gpu.volume(&v)));
                }
            }
            self.volume_worker.want(if self.volume.as_ref().is_some_and(|v| v.0 == key) { vec![] } else { vec![key] });
        } else if self.volume.as_ref().is_some_and(|v| v.0.series != s) {
            self.gpu.free_volume(self.volume.take().unwrap().1);
        }
        self.make_lines(&s);
    }

    fn exchange_thumbs(&mut self, s: &SeriesRef) {
        let series = s.get().clone();
        let (nk, nc) = (series.planes(), series.channels.len());
        let t = self.looks[s].t;
        if self.thumbs.as_ref().is_none_or(|x| x.series != *s) {
            if let Some(old) = self.thumbs.take() {
                old.tex.iter().for_each(|t| self.gpu.free(t.id));
            }
            let (every, reduce) = thumb_scale(&series);
            let (layers, (w, h)) = (nk.div_ceil(every), series.size_px());
            let tex = (0..nc).map(|c| self.gpu.array((w / reduce).max(1), (h / reduce).max(1), layers, series.pixel(c))).collect();
            self.thumbs = Some(Thumbs { series: s.clone(), t, every, reduce, tex, loaded: vec![false; layers * nc], ever: vec![false; layers * nc], range: vec![None; nc] });
        }
        let th = self.thumbs.as_mut().unwrap();
        if th.t != t {
            th.t = t;
            th.loaded.fill(false);
        }
        let layers = th.layers();
        let mut changed = false;
        for (k, p) in self.thumb_worker.take_up_to(48) {
            if k.series != *s || k.t != t || k.reduce != th.reduce {
                continue;
            }
            let layer = k.k / th.every;
            self.gpu.set_layer(&th.tex[k.ch], layer, &p);
            th.loaded[k.ch * layers + layer] = true;
            th.ever[k.ch * layers + layer] = true;
            let r = data::auto_range(std::iter::once(&p));
            th.range[k.ch] = match (th.range[k.ch], r) {
                (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
                (a, b) => b.or(a),
            };
            changed = true;
        }
        // the planes near the one shown first
        let look = self.looks.get_mut(s).unwrap();
        let here = look.k / th.every;
        let mut want: Vec<(usize, PlaneKey)> = (0..nc * layers)
            .filter(|i| !th.loaded[*i])
            .map(|i| {
                let (ch, l) = (i / layers, i % layers);
                (l.abs_diff(here) + if look.channels[ch].on { 0 } else { layers }, PlaneKey { series: s.clone(), ch, k: l * th.every, t, reduce: th.reduce })
            })
            .collect();
        want.sort_by_key(|w| w.0);
        self.thumb_worker.want(want.into_iter().map(|w| w.1).collect());
        if changed {
            for (c, r) in look.channels.iter_mut().zip(&th.range) {
                if let (true, Some(r)) = (c.auto, r) {
                    (c.lo, c.hi) = *r;
                }
            }
        }
        if !look.chosen {
            let key = CurveKey { series: s.clone(), ch: look.channels.iter().position(|c| c.on).unwrap_or(0), t, roi: None };
            if let Some(c) = self.curves.get(&key) {
                look.chosen = true;
                look.k = first_plane(&series, &c.mean);
            }
        }
    }

    fn plane_keys(&self, s: &SeriesRef, k: usize) -> Vec<PlaneKey> {
        let (w, h) = s.get().size_px();
        let reduce = w.max(h).div_ceil(self.gpu.max_side.min(8192));
        let look = &self.looks[s];
        (0..look.channels.len()).filter(|c| look.channels[*c].on).map(|ch| PlaneKey { series: s.clone(), ch, k, t: look.t, reduce }).collect()
    }

    fn exchange_planes(&mut self, s: &SeriesRef) {
        for (k, p) in self.plane_worker.take() {
            let t = self.gpu.picture(&p.0);
            self.planes.push((k, t, p.1));
        }
        let look = &self.looks[s];
        let n = s.get().planes();
        // the plane shown, then its neighbours, so stepping and playing find them ready
        let ahead: &[isize] = if self.playing.is_some() { &[0, 1, 2, 3, 4] } else { &[0, 1, -1] };
        let ks: Vec<usize> = ahead.iter().map(|d| (look.k as isize + d).rem_euclid(n as isize) as usize).collect();
        // the other views need only the histograms of the one shown
        let near = if self.view == View::Plane { ks.len() } else { 1 };
        let want: Vec<PlaneKey> = ks.into_iter().take(near).flat_map(|k| self.plane_keys(s, k)).collect();
        let mut used = 0;
        let mut keep = vec![];
        for (k, t, h) in std::mem::take(&mut self.planes).into_iter().rev() {
            used += t.w * t.h * t.kind.bytes();
            if want.contains(&k) || (used < PLANE_BUDGET && k.series == *s) {
                keep.push((k, t, h));
            } else {
                self.gpu.free(t.id);
            }
        }
        keep.reverse();
        self.planes = keep;
        self.plane_worker.want(want.into_iter().filter(|k| !self.planes.iter().any(|p| p.0 == *k)).collect());
    }

    fn exchange_band(&mut self, s: &SeriesRef) {
        let look = &self.looks[s];
        let ch = look.channels.iter().position(|c| c.on).unwrap_or(0);
        let key = BandKey { series: s.clone(), ch, t: look.t, from: look.band.0, to: look.band.1, how: look.combine };
        for (k, v) in self.band_worker.take() {
            if k.series == *s {
                let (tex, range) = match v {
                    BandImage::Gray(p, (lo, hi)) => (self.gpu.picture(&p), Some((lo, hi))),
                    BandImage::Rgb { w, h, data } => (self.gpu.picture_rgb(w, h, &data), None),
                };
                if let Some((_, old, _)) = self.band.replace((k, tex, range)) {
                    self.gpu.free(old.id);
                }
            }
        }
        let have = self.band.as_ref().is_some_and(|b| b.0 == key);
        self.band_worker.want(if self.view == View::Band && !have { vec![key] } else { vec![] });
    }

    fn make_lines(&mut self, s: &SeriesRef) {
        let wanted = wanted_curves(&self.selected, &self.looks[s]);
        let o = self.settings.options;
        let look = &self.looks[s];
        let base = |k: &CurveKey| base_of(&o, look, self.reference.as_ref(), k);
        let mut need: Vec<CurveKey> = wanted.iter().map(|w| w.2.clone()).collect();
        need.extend(wanted.iter().filter_map(|w| base(&w.2)));
        if !look.chosen {
            // regions from the last time leave the whole image unmeasured, which the first plane is chosen by
            need.push(CurveKey { series: s.clone(), ch: look.channels.iter().position(|c| c.on).unwrap_or(0), t: look.t, roi: None });
        }
        let mut seen = HashSet::new();
        need.retain(|k| seen.insert(k.clone()));
        if self.curves.len() > 4000 {
            self.curves.retain(|k, _| seen.contains(k));
        }
        self.curve_worker.want(need.into_iter().filter(|k| !self.curves.contains_key(k)).collect());
        let mut h = DefaultHasher::new();
        for (label, color, k) in &wanted {
            (label, color, k, base(k)).hash(&mut h);
        }
        (self.arrivals, format!("{o:?}")).hash(&mut h);
        if o.scale == Scale::Here {
            look.k.hash(&mut h);
        }
        let sig = h.finish();
        if sig == self.lines_made_from {
            return;
        }
        let here = s.get().axis_values()[look.k];
        let mut lines = vec![];
        for (label, color, key) in &wanted {
            let b = base(key);
            let (Some(c), true) = (self.curves.get(key), b.as_ref().is_none_or(|b| self.curves.contains_key(b))) else {
                return; // keep the last complete graph while a region is being dragged
            };
            lines.push(line_of((label, *color, key), c, b.as_ref().map(|b| (b, &*self.curves[b])), &o, here));
        }
        if o.compare != Compare::None && lines.len() > 1 {
            lines.extend(profile::compare(&lines[0], &lines[1], o.compare));
        }
        self.lines = lines;
        self.sources = wanted.into_iter().map(|w| w.2).collect();
        self.lines_made_from = sig;
    }

    fn axis_label(s: &Series) -> &'static str {
        match (s.kind(), s.axis().map(|d| d.id)) {
            (Kind::Lambda, Some(crate::lif::LAMBDA_EX)) => "Excitation wavelength (nm)",
            (Kind::Lambda, _) => "Emission wavelength (nm)",
            (Kind::Stack, _) if s.unit().is_empty() => "Plane",
            (Kind::Stack, _) => "Depth (µm)",
            (Kind::Time, _) if s.unit().is_empty() => "Frame",
            (Kind::Time, _) => "Time (s)",
            _ => "Channel",
        }
    }

    fn value_label(o: &Options) -> &'static str {
        match o.scale {
            Scale::Raw => "Mean intensity",
            Scale::Peak => "Intensity / peak",
            Scale::Area => "Intensity / area",
            Scale::Here => "Intensity / value here",
            Scale::First => "F / F₀",
        }
    }

    fn plane_name(s: &Series, xs: &[f64], k: usize) -> String {
        match s.kind() {
            Kind::Lambda => format!("{} nm", crate::math::fmt(xs[k])),
            Kind::Stack if s.unit().is_empty() => format!("Plane {}", k + 1),
            Kind::Time if s.unit().is_empty() => format!("Frame {}", k + 1),
            Kind::Stack => format!("{} µm", crate::math::fmt(xs[k])),
            Kind::Time => clock(xs[k]),
            Kind::Image => String::new(),
        }
    }

    /// The colour of the plane shown: its own wavelength in a lambda scan, white otherwise.
    fn accent(&self, s: &SeriesRef) -> Color32 {
        if s.get().kind() == Kind::Lambda { theme::wave(s.get().axis_values()[self.looks[s].k]) } else { Color32::WHITE }
    }

    fn step(&mut self, by: isize) {
        let Some(s) = self.current() else { return };
        let n = s.get().planes() as isize;
        let l = self.look(&s);
        l.k = (l.k as isize + by).clamp(0, n - 1) as usize;
        l.chosen = true;
    }

    fn play(&mut self, ctx: &egui::Context) {
        let (Some(start), Some(s)) = (self.playing, self.current()) else { return };
        let gap = 1.0 / self.settings.fps;
        let since = start.elapsed().as_secs_f32();
        if since >= gap {
            let (time, repeat) = (self.play_time, self.settings.repeat);
            let n = if time { s.get().times() } else { s.get().planes() };
            let l = self.look(&s);
            let at = if time { &mut l.t } else { &mut l.k };
            let end = *at + 1 >= n;
            if !end || repeat {
                *at = (*at + 1) % n;
                l.chosen = true;
            }
            self.playing = (!end || repeat).then(Instant::now);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f32((gap - since).clamp(0.001, gap)));
    }

    fn fit(&mut self) {
        self.zoom = 1.0;
        self.centre = None;
        self.camera = Camera { fov: self.settings.volume.fov, ..Camera::default() };
    }

    fn toggle_play(&mut self, time: bool) {
        let Some(s) = self.current() else { return };
        let n = if time { s.get().times() } else { s.get().planes() };
        self.play_time = time;
        self.playing = if self.playing.is_none() && n > 1 { Some(Instant::now()) } else { None };
        // from the start again when it stands at the end
        if self.playing.is_some() && !self.settings.repeat {
            let l = self.look(&s);
            let at = if time { &mut l.t } else { &mut l.k };
            if *at + 1 == n {
                *at = 0;
            }
        }
    }

    fn view_fits(&self, v: View, kind: Kind, s: &Series) -> bool {
        match v {
            View::Plane => true,
            View::All => s.planes() * s.channels.len() > 1,
            View::Band => s.planes() > 1,
            View::Volume => kind == Kind::Stack,
            View::Unmixed => kind == Kind::Lambda && self.mixer.outcome.is_some(),
        }
    }
}

/// Which curves the graph shows: label, colour and where its numbers come from.
fn wanted_curves(selected: &[SeriesRef], look: &Look) -> Vec<(String, [u8; 3], CurveKey)> {
    let on: Vec<&Region> = look.regions.iter().filter(|r| r.on).collect();
    let regions: Vec<Option<&Region>> = if on.is_empty() { vec![None] } else { on.into_iter().map(Some).collect() };
    let kind = selected[0].get().kind();
    let mut out = vec![];
    for x in selected {
        let series = x.get();
        if series.kind() != kind {
            continue;
        }
        let (w, h) = series.size_px();
        let chans: Vec<usize> = (0..series.channels.len()).filter(|c| look.channels.get(*c).is_some_and(|c| c.on)).collect();
        for r in &regions {
            if r.is_some_and(|r| r.roi.x1 > w as i32 || r.roi.y1 > h as i32) {
                continue;
            }
            for &ch in &chans {
                let mut label = vec![];
                if selected.len() > 1 {
                    label.push(series.name.clone());
                }
                if let Some(r) = r {
                    label.push(format!("Region {}", r.id));
                }
                if chans.len() > 1 {
                    label.push(channel_name(series, ch));
                }
                let color = if selected.len() == 1 && chans.len() == 1 {
                    r.map_or([232; 3], |r| look.color(r.id))
                } else if selected.len() == 1 && regions.len() == 1 {
                    let c = lut::colour(look.channels[ch].lut, 550.0);
                    c.map(|v| ((v * 0.75 + 0.25) * 255.0) as u8)
                } else {
                    theme::SERIES[out.len() % theme::SERIES.len()]
                };
                let label = if label.is_empty() { series.name.clone() } else { label.join(", ") };
                let t = look.t.min(series.times() - 1);
                out.push((label, color, CurveKey { series: x.clone(), ch, t, roi: r.map(|r| r.roi) }));
            }
        }
    }
    out.truncate(48);
    out
}

/// The curve taken off another one as its background, if it comes from a curve.
fn base_of(o: &Options, look: &Look, reference: Option<&SeriesRef>, k: &CurveKey) -> Option<CurveKey> {
    match o.background {
        Background::Region => look.backdrop.map(|b| CurveKey { roi: Some(b), ..k.clone() }),
        Background::Series => reference.filter(|r| r.get().kind() == k.series.get().kind()).map(|r| CurveKey { series: r.clone(), ch: k.ch.min(r.get().channels.len() - 1), t: 0, roi: None }),
        _ => None,
    }
}

/// A measured curve with the chosen background, smoothing, scale and fit.
fn line_of((label, color, key): (&str, [u8; 3], &CurveKey), c: &Curve, base: Option<(&CurveKey, &Curve)>, o: &Options, here: f64) -> Line {
    let bx = base.map(|b| b.0.series.get().axis_values());
    let of_base = base.as_ref().map(|b| &b.1.note).filter(|n| !n.is_empty()).map(|n| format!("background: {n}"));
    let note = [Some(c.note.clone()).filter(|n| !n.is_empty()), of_base].into_iter().flatten().collect::<Vec<_>>().join("; ");
    let base = base.zip(bx.as_ref()).map(|(b, x)| (x.as_slice(), b.1.mean.as_slice()));
    Line { note, ..profile::build(profile::Raw { label: label.into(), color, x: &key.series.get().axis_values(), mean: &c.mean, sd: &c.sd, base }, o, here) }
}

/// Every how many planes the small pictures are made, and how much each is reduced.
fn thumb_scale(s: &Series) -> (usize, usize) {
    let every = s.planes().div_ceil(1024);
    let (w, h) = s.size_px();
    let bytes: usize = (0..s.channels.len()).map(|c| w * h * s.planes().div_ceil(every) * s.pixel(c).bytes()).sum();
    (every, (1..).find(|f| bytes / (f * f) <= THUMB_BUDGET && w.max(h) / f <= 1024).unwrap())
}

/// The plane to begin with: the brightest one, but the first of a time series.
fn first_plane(s: &Series, mean: &[f64]) -> usize {
    if s.kind() == Kind::Time { 0 } else { (0..mean.len()).filter(|k| mean[*k].is_finite()).max_by(|a, b| mean[*a].total_cmp(&mean[*b])).unwrap_or(0) }
}

/// The channels switched on, in their colours, added up as RGBA.
fn merged(s: &SeriesRef, look: &Look, k: usize, t: usize, reduce: usize) -> Result<(Vec<u8>, usize, usize), String> {
    let x = s.get().axis_values()[k];
    let on: Vec<(usize, &Channel)> = look.channels.iter().enumerate().filter(|c| c.1.on).collect();
    let planes: Vec<Plane> = on.iter().map(|(ch, _)| data::plane(&PlaneKey { series: s.clone(), ch: *ch, k, t, reduce })).collect();
    let layers: Vec<_> = planes.iter().zip(&on).map(|(p, (_, c))| (p, lut::table(c.lut, x), (c.lo, c.hi))).collect();
    let first = planes.first().ok_or("No channel is switched on")?;
    Ok((crate::export::colourise(&layers), first.w, first.h))
}

/// Height of the menu bar.
const TOOLROW: f32 = 25.0;

fn channel_name(s: &Series, c: usize) -> String {
    let ch = &s.channels[c];
    ch.detector.clone().unwrap_or_else(|| format!("Channel {}", c + 1))
}

fn clock(s: f64) -> String {
    if s < 60.0 { format!("{s:.1} s") } else if s < 3600.0 { format!("{}:{:04.1}", (s / 60.0) as u64, s % 60.0) } else { format!("{}:{:02}:{:02}", (s / 3600.0) as u64, (s / 60.0) as u64 % 60, s as u64 % 60) }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.open(dropped, ctx);
        }
        self.finish_snapshot(ctx);
        self.keys(ctx);
        self.play(ctx);
        self.exchange();
        if self.fits_time_only() {
            self.settings.options.fit = Fit::None;
        }
        let current = self.current();
        if let Some((s, e)) = self.selected.iter().filter(|s| !self.told.contains(*s)).find_map(|s| Some((s.clone(), s.get().damage()?))) {
            self.say(format!("{}, {}: {e}. Values measured there are left empty.", s.file.file_name(), s.get().name), true);
            self.told.insert(s);
        }
        if let Some(s) = &current {
            self.remember(s);
        }
        let layout = self.settings.layout;
        if !self.full {
            self.menus(ctx);
            self.toolbar(ctx);
            self.status(ctx);
        }
        let probe = self.probe.take();
        let (docks, wide) = (!self.full && !self.files.is_empty(), ctx.content_rect().size());
        if docks && layout.left {
            egui::SidePanel::left("explorer").default_width((wide.x * 0.17).clamp(184.0, 270.0)).width_range(180.0..=520.0).frame(theme::dock()).show(ctx, |ui| self.files_panel(ui));
        }
        if let Some(s) = current.as_ref().filter(|_| docks) {
            if layout.right {
                egui::SidePanel::right("properties").default_width((wide.x * 0.2).clamp(252.0, 300.0)).width_range(250.0..=460.0).frame(theme::dock()).show(ctx, |ui| self.side_panel(ui, s));
            }
            if layout.bottom && (self.view != View::Volume || !matches!(layout.tab, Tab::Profile)) {
                // bars need less room than a graph
                let (id, high) = if s.get().kind() == Kind::Image && matches!(layout.tab, Tab::Profile | Tab::Results | Tab::Messages) { ("bars", 150.0) } else { ("profile", (wide.y * 0.28).clamp(196.0, 360.0)) };
                egui::TopBottomPanel::bottom(id).resizable(true).default_height(high).height_range(110.0..=wide.y * 0.65).frame(theme::dock()).show(ctx, |ui| self.bottom_dock(ui, s));
            }
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(if current.is_some() { theme::STAGE } else { theme::FIELD })).show(ctx, |ui| match &current {
            Some(s) => {
                if !self.full {
                    self.viewer_head(ui, s);
                }
                self.navigation(ui, s);
                if self.view == View::Volume { self.volume_stage(ui, s) } else { self.image_stage(ui, s) }
            }
            None => self.welcome(ui),
        });
        if probe != self.probe {
            ctx.request_repaint(); // the status bar was drawn before the image
        }
        self.dialogs(ctx);
        self.notices(ctx);
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let r = ctx.content_rect();
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, "drop".into()));
            p.rect_filled(r, 0.0, Color32::from_black_alpha(170));
            p.text(r.center(), egui::Align2::CENTER_CENTER, "Drop to open", theme::strong(22.0), Color32::WHITE);
        }
        #[cfg(any(debug_assertions, feature = "script"))]
        if let Some(mut d) = self.demo.take()
            && !d.run(self, ctx) {
                self.demo = Some(d);
            }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.keep();
        if !self.settings.remember {
            self.settings.recent.clear();
            self.kept.clear();
        }
        let mut settings = self.settings.clone();
        if !settings.remember {
            settings.compare.forget();
        }
        eframe::set_value(storage, "settings", &settings);
        eframe::set_value(storage, "kept", &self.kept);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let sample = files::sample_path();
        self.close(None);
        // in use by another window or not there, it just stays
        if std::fs::remove_file(&sample).is_ok()
            && let Some(p) = sample.parent() {
                let _ = std::fs::remove_dir(p);
            }
    }
}

impl App {
    /// A fit that does not suit the kind of series shown is switched off rather than drawn as nonsense.
    fn fits_time_only(&self) -> bool {
        self.current().is_some_and(|s| !fit_suits(self.settings.options.fit, s.get().kind()))
    }
}

fn fit_suits(f: Fit, k: Kind) -> bool {
    match f {
        Fit::Exponential => k == Kind::Time,
        Fit::Gauss(_) => matches!(k, Kind::Lambda | Kind::Stack),
        Fit::None => true,
    }
}

/// Counts to the 0..1 of a texture.
fn to_unit(tex: &Tex, r: (f32, f32)) -> (f32, f32) {
    (r.0 / unit(tex.kind), r.1 / unit(tex.kind))
}

#[cfg(any(debug_assertions, feature = "script"))]
impl App {
    /// File, name and kind of every series, in the order the steps count them.
    pub(crate) fn demo_series(&self) -> Vec<String> {
        self.files.iter().flat_map(|f| f.series.iter().map(|s| format!("{}\t{}\t{:?}\t{}", f.path.display(), s.path, s.kind(), s.planes()))).collect()
    }

    pub(crate) fn demo_ready(&self) -> bool {
        let whole = self.thumbs.as_ref().is_some_and(|t| Some(&t.series) == self.current().as_ref() && t.loaded.iter().all(|l| *l));
        self.opening == 0 && whole && !self.lines.is_empty() && (self.view != View::Volume || self.volume.is_some())
    }

    /// One step of a scripted check.
    pub(crate) fn demo_step(&mut self, word: &str, rest: &str, ctx: &egui::Context) {
        let n: Vec<f32> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        let s = self.current();
        match word {
            "series" | "add" => {
                let all: Vec<SeriesRef> = self.files.iter().flat_map(|f| (0..f.series.len()).map(|idx| SeriesRef { file: f.clone(), idx })).collect();
                self.select(all[n[0] as usize].clone(), word == "add");
            }
            "view" => self.view = [View::Plane, View::All, View::Band, View::Volume, View::Unmixed][n[0] as usize],
            "region" => {
                let shape = if n.len() > 4 { Shape::Ellipse } else { Shape::Rect };
                let l = self.look(&s.unwrap());
                let id = l.regions.len() + 1;
                l.regions.push(Region { id, roi: Roi { shape, x0: n[0] as i32, y0: n[1] as i32, x1: n[2] as i32, y1: n[3] as i32 }, on: true });
                l.picked = Some(id);
            }
            "plane" => self.look(&s.unwrap()).k = n[0] as usize,
            "band" => {
                let l = self.look(&s.unwrap());
                l.band = (n[0] as usize, n[1] as usize);
                l.combine = [Combine::Mean, Combine::Sum, Combine::Max, Combine::Colour][n[2] as usize];
            }
            "lut" => self.look(&s.unwrap()).channels[0].lut = n[0] as usize,
            "size" => ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(n[0], n[1]))),
            "zoom" => self.zoom = n[0],
            "act" => {
                let all = action::KEYS.iter().map(|k| k.0).chain([Action::FullRange, Action::ResetLayout, Action::ShowTab(Tab::Results), Action::ShowTab(Tab::Messages), Action::ShowTab(Tab::Compare), Action::ExportMany, Action::ExportMovie, Action::ShowTab(Tab::Beads), Action::ShowTab(Tab::Unmixing), Action::RefCurves, Action::RefBrightest, Action::RefFind, Action::RefRefine, Action::RefCount, Action::RefClear, Action::RefPixel, Action::Unmix, Action::FindBeads, Action::FollowBeads, Action::ClearBeads, Action::ShowTab(Tab::Profile), Action::About, Action::Licenses, Action::ClearHistory, Action::ClearRegions, Action::ScaleBar, Action::Sample]);
                let a = all.into_iter().find(|a| a.label() == rest).unwrap_or_else(|| panic!("unknown action {rest}"));
                self.run(a, ctx);
            }
            "fit" => self.settings.options.fit = if n[0] == 9.0 { Fit::Exponential } else if n[0] == 0.0 { Fit::None } else { Fit::Gauss(n[0] as u8) },
            "scale" => self.settings.options.scale = [Scale::Raw, Scale::Peak, Scale::Area, Scale::Here, Scale::First][n[0] as usize],
            "compare" => self.settings.options.compare = [Compare::None, Compare::Difference, Compare::Ratio][n[0] as usize],
            "sd" => self.settings.options.sd = n[0] > 0.0,
            "ion" => drop(self.settings.ions.insert(n[0] as usize)),
            "beads" => {
                use beads::Part::*;
                self.settings.beads.part = [Table, Intensity, Radial, Diffusion][n[0] as usize];
                self.beads.get_mut(&s.unwrap()).unwrap().picked = (n.len() > 1).then(|| n[1] as usize - 1);
            }
            "chart" => self.demo_chart(&n),
            // as if the program was left and started again with the same files
            "again" => {
                self.keep();
                self.looks.clear();
                self.history.clear();
                self.after_select();
            }
            "export" => self.demo_export(rest, ctx),
            "beadsize" => self.settings.beads.set_size(n[0] as f64, n[1] as f64),
            "pixel" => self.mixer.pixel = Some((n[0] as usize, n[1] as usize)),
            "spectra" => self.references_from_file(rest.as_ref()),
            "volume" => (self.settings.volume.mode, self.settings.volume.depth) = (n[0] as i32, n[1] > 0.0),
            "tiff" => {
                let s = s.unwrap();
                crate::export::save_tiff(&s.file, s.idx, rest.as_ref(), |_| true).unwrap()
            }
            "curves" if self.lines.is_empty() => println!("no curves for {rest}"),
            "curves" => std::fs::write(rest, profile::table(&self.lines, "x", ',')).unwrap(),
            "figure" => crate::export::save_figure(&self.figure(&s.unwrap()), rest.as_ref(), 300.0).unwrap(),
            "picture" => {
                let s = s.unwrap();
                let (rgba, w, h) = self.render(&s, &self.looks[&s]).unwrap();
                crate::export::save_picture(rgba, w, h, s.get().pixel_um(), rest.as_ref()).unwrap()
            }
            "ready" => {
                let t = self.thumbs.as_ref().map_or(0, |t| t.loaded.iter().filter(|l| !**l).count());
                println!("{rest}: {t} pictures and {} curves missing, {} files opening", usize::from(self.lines.is_empty()), self.opening);
            }
            "bench" => {
                // the cost of a frame while the range, the plane and a region change
                println!("{rest}: {:.2} ms a frame", ctx.input(|i| i.stable_dt) * 1e3);
            }
            _ => panic!("unknown step {word}"),
        }
    }
}
