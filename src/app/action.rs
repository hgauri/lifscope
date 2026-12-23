//! Everything the program can be told to do, once: menus, toolbar, keys and context menus all go through here.
use super::*;
use crate::theme::Icon;
use eframe::egui::{KeyboardShortcut, Ui};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Action {
    OpenFiles,
    OpenFolder,
    Sample,
    CloseAll,
    SaveView,
    CopyView,
    SaveStack,
    ExportMany,
    ExportMovie,
    SaveGraph,
    SaveGraphSvg,
    SaveCurves,
    CopyCurves,
    SaveResults,
    CopyResults,
    Quit,
    Undo,
    Redo,
    RemoveRegion,
    ClearRegions,
    Find,
    Show(View),
    ZoomIn,
    ZoomOut,
    Fit,
    ActualSize,
    AutoRange,
    FullRange,
    ScaleBar,
    Use(Tool),
    Play,
    Step(isize),
    First,
    Last,
    Left,
    Right,
    Bottom,
    FullScreen,
    ResetLayout,
    ShowTab(Tab),
    FindBeads,
    FollowBeads,
    ClearBeads,
    RefCurves,
    RefPixel,
    RefFiles,
    RefBrightest,
    RefFind,
    RefRefine,
    RefCount,
    RefClear,
    Unmix,
    SaveMaps,
    ClearHistory,
    Shortcuts,
    Licenses,
    About,
}

use Action::*;

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = Modifiers { alt: false, ctrl: false, shift: true, mac_cmd: false, command: true };

/// What the key is called that Windows calls Ctrl.
pub(super) const CTRL_NAME: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
/// On a Mac F11 shows the desktop.
const FULL: (Modifiers, Key) = if cfg!(target_os = "macos") { (Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: true, command: true }, Key::F) } else { (NONE, Key::F11) };

/// Keys, the more specific combination first. Those without Ctrl wait while text is being typed.
pub(super) const KEYS: [(Action, Modifiers, Key); 43] = [
    (FullScreen, FULL.0, FULL.1),
    (OpenFolder, CTRL_SHIFT, Key::O),
    (OpenFiles, CTRL, Key::O),
    (CopyView, CTRL_SHIFT, Key::C),
    (SaveView, CTRL, Key::S),
    (SaveGraph, CTRL, Key::E),
    (SaveStack, CTRL, Key::T),
    (Quit, CTRL, Key::Q),
    (Redo, CTRL_SHIFT, Key::Z),
    (Redo, CTRL, Key::Y),
    (Undo, CTRL, Key::Z),
    (Find, CTRL, Key::F),
    (ZoomIn, CTRL, Key::Plus),
    (ZoomIn, CTRL, Key::Equals),
    (ZoomOut, CTRL, Key::Minus),
    (Fit, CTRL, Key::Num0),
    (ActualSize, CTRL, Key::Num1),
    (AutoRange, CTRL_SHIFT, Key::A),
    (Left, CTRL, Key::B),
    (Bottom, CTRL, Key::J),
    (Right, CTRL, Key::I),
    (Shortcuts, NONE, Key::F1),
    (RemoveRegion, NONE, Key::Delete),
    (RemoveRegion, NONE, Key::Backspace),
    (Show(View::Plane), NONE, Key::Num1),
    (Show(View::All), NONE, Key::Num2),
    (Show(View::Band), NONE, Key::Num3),
    (Show(View::Volume), NONE, Key::Num4),
    (Use(Tool::Hand), NONE, Key::H),
    (Use(Tool::Rect), NONE, Key::R),
    (Use(Tool::Ellipse), NONE, Key::E),
    (Fit, NONE, Key::F),
    (Play, NONE, Key::P),
    (Step(-1), NONE, Key::ArrowLeft),
    (Step(1), NONE, Key::ArrowRight),
    (Step(-1), NONE, Key::ArrowUp),
    (Step(1), NONE, Key::ArrowDown),
    (Step(-10), NONE, Key::PageUp),
    (Step(10), NONE, Key::PageDown),
    (First, NONE, Key::Home),
    (Last, NONE, Key::End),
    (ZoomIn, NONE, Key::Plus),
    (ZoomOut, NONE, Key::Minus),
];

impl Action {
    pub(super) fn label(self) -> &'static str {
        match self {
            OpenFiles => "Open files…",
            OpenFolder => "Open folder…",
            Sample => "Open the sample",
            CloseAll => "Close all files",
            SaveView => "Save image as PNG…",
            CopyView => "Copy view",
            SaveStack => "Export all images as TIFF…",
            ExportMany => "Export several series…",
            ExportMovie => "Export movie…",
            SaveGraph => "Save graph as PNG…",
            SaveGraphSvg => "Save graph as SVG…",
            SaveCurves => "Export curves as CSV…",
            CopyCurves => "Copy curves",
            SaveResults => "Export results as CSV…",
            CopyResults => "Copy results",
            Quit => if cfg!(target_os = "macos") { "Quit" } else { "Exit" },
            Undo => "Undo region change",
            Redo => "Redo region change",
            RemoveRegion => "Remove region",
            ClearRegions => "Remove all regions",
            Find => "Find a series",
            Show(View::Plane) => "Single image",
            Show(View::All) => "Gallery",
            Show(View::Band) => "Projection",
            Show(View::Volume) => "3D volume",
            ZoomIn => "Zoom in",
            ZoomOut => "Zoom out",
            Fit => "Fit to window",
            ActualSize => "Actual size",
            AutoRange => "Auto contrast",
            FullRange => "Full intensity range",
            ScaleBar => "Scale bar",
            Use(Tool::Hand) => "Move image",
            Use(Tool::Rect) => "Rectangle region",
            Use(Tool::Ellipse) => "Ellipse region",
            Play => "Play",
            Step(-1) => "Previous image",
            Step(1) => "Next image",
            Step(d) if d < 0 => "Ten images back",
            Step(_) => "Ten images forward",
            First => "First image",
            Last => "Last image",
            Left => "Explorer",
            Right => "Properties",
            Bottom => "Graphs and results",
            FullScreen => "Full screen, image only",
            ResetLayout => "Reset layout",
            ShowTab(Tab::Profile) => "Profile",
            ShowTab(Tab::Results) => "Results table",
            ShowTab(Tab::Compare) => "Compare series",
            ShowTab(Tab::Beads) => "Beads",
            ShowTab(Tab::Unmixing) => "Unmixing",
            ShowTab(Tab::Messages) => "Messages",
            FindBeads => "Find beads",
            FollowBeads => "Follow through time",
            ClearBeads => "Remove beads",
            RefCurves => "Add the curves of the profile",
            RefPixel => "Add the pixel clicked",
            RefFiles => "Add from a table (CSV)…",
            RefBrightest => "Add the selected series",
            RefFind => "Find pure spectra in the scan",
            RefRefine => "Refine the references on the scan",
            RefCount => "How many are there?",
            RefClear => "Remove all references",
            Unmix => "Unmix",
            SaveMaps => "Save maps as TIFF…",
            Show(View::Unmixed) => "Unmixed",
            Shortcuts => "Keyboard and mouse",
            ClearHistory => "Clear history",
            Licenses => "Licenses",
            About => "About LifScope",
        }
    }

    pub(super) fn icon(self) -> Icon {
        match self {
            OpenFiles => Icon::FolderOpen,
            OpenFolder => Icon::Folder,
            SaveView => Icon::ImageDown,
            CopyView | CopyCurves | CopyResults => Icon::Copy,
            ExportMovie => Icon::Film,
            SaveGraph => Icon::Chart,
            SaveCurves | SaveResults | SaveStack => Icon::Save,
            Undo => Icon::Undo,
            Redo => Icon::Redo,
            RemoveRegion | ClearRegions => Icon::Trash,
            ZoomIn => Icon::ZoomIn,
            ZoomOut => Icon::ZoomOut,
            Fit => Icon::Fit,
            ActualSize => Icon::Scaling,
            AutoRange => Icon::Auto,
            Use(Tool::Hand) => Icon::Hand,
            Use(Tool::Rect) => Icon::Rect,
            Use(Tool::Ellipse) => Icon::Ellipse,
            Left => Icon::PanelLeft,
            Right => Icon::PanelRight,
            Bottom => Icon::PanelBottom,
            FullScreen => Icon::Expand,
            _ => Icon::Info,
        }
    }

    pub(super) fn keys(self, ctx: &egui::Context) -> String {
        KEYS.iter().find(|k| k.0 == self).map_or(String::new(), |k| ctx.format_shortcut(&KeyboardShortcut::new(k.1, k.2)))
    }
}

impl App {
    /// Whether it can be done now; what cannot is greyed out rather than hidden.
    pub(super) fn can(&self, a: Action) -> bool {
        let s = self.current();
        let look = s.as_ref().map(|s| &self.looks[s]);
        match a {
            CloseAll | Left | Right | Bottom | ShowTab(_) | Find => !self.files.is_empty(),
            SaveView | CopyView | Fit | ScaleBar | FullScreen => s.is_some(),
            SaveStack | ExportMany => s.is_some() && self.saving.is_none(),
            ExportMovie => s.is_some_and(|s| s.get().planes() * s.get().times() > 1) && self.saving.is_none(),
            SaveGraph | SaveGraphSvg if self.comparing() => !self.shown.sheet.rows.is_empty(),
            SaveGraph | SaveGraphSvg | SaveCurves | CopyCurves if self.analysis() => !self.shown.lines.is_empty(),
            SaveResults | CopyResults if self.analysis() => !self.shown.sheet.rows.is_empty(),
            SaveGraph | SaveGraphSvg | SaveCurves | CopyCurves | SaveResults | CopyResults => !self.lines.is_empty() && self.view != View::Volume,
            FindBeads => s.is_some() && self.saving.is_none(),
            FollowBeads => s.is_some_and(|s| s.get().kind() == Kind::Time && self.beads.contains_key(&s)) && self.saving.is_none(),
            RefCurves | RefBrightest | RefFind | RefRefine | RefCount => self.is_lambda() && self.saving.is_none(),
            RefPixel => self.is_lambda() && self.mixer.pixel.is_some() && self.saving.is_none(),
            RefFiles => self.is_lambda(),
            RefClear => !self.mixer.refs.is_empty(),
            Unmix => self.is_lambda() && !self.mixer.refs.is_empty() && self.saving.is_none(),
            SaveMaps => self.mixer.outcome.is_some(),
            ClearBeads => s.is_some_and(|s| self.beads.contains_key(&s)),
            Undo => s.as_ref().and_then(|s| self.history.get(s)).is_some_and(|h| !h.undo.is_empty()),
            Redo => s.as_ref().and_then(|s| self.history.get(s)).is_some_and(|h| !h.redo.is_empty()),
            RemoveRegion => look.is_some_and(|l| l.picked.is_some()),
            ClearRegions => look.is_some_and(|l| !l.regions.is_empty() || l.backdrop.is_some()),
            Show(v) => s.is_some_and(|s| self.view_fits(v, s.get().kind(), s.get())),
            ZoomIn | ZoomOut => s.is_some(),
            ActualSize | Use(_) => s.is_some() && self.view != View::Volume,
            AutoRange | FullRange => s.is_some() && !matches!(self.view, View::Band | View::Unmixed),
            Play | Step(_) | First | Last => s.is_some_and(|s| s.get().planes() * s.get().times() > 1),
            _ => true,
        }
    }

    fn is_on(&self, a: Action) -> bool {
        match a {
            Use(t) => self.settings.tool == t && self.view != View::Volume,
            Show(v) => self.view == v,
            ScaleBar => self.settings.scale_bar,
            Left => self.settings.layout.left,
            Right => self.settings.layout.right,
            Bottom => self.settings.layout.bottom,
            FullScreen => self.full,
            _ => false,
        }
    }

    pub(crate) fn run(&mut self, a: Action, ctx: &egui::Context) {
        if !self.can(a) {
            return;
        }
        let s = self.current();
        match a {
            OpenFiles => self.open_files(ctx),
            OpenFolder => self.open_folder(ctx),
            Sample => self.open_sample(ctx),
            CloseAll => self.close(None),
            SaveView => self.save_view(ctx),
            CopyView => self.copy_view(ctx),
            SaveStack => self.save_stack(ctx),
            ExportMany | ExportMovie => self.open_export(a == ExportMovie),
            SaveGraph => self.save_graph("png"),
            SaveGraphSvg => self.save_graph("svg"),
            SaveCurves | CopyCurves | SaveResults | CopyResults => self.save_numbers(ctx, matches!(a, SaveCurves | CopyCurves), matches!(a, CopyCurves | CopyResults)),
            Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Undo | Redo => self.go_back(&s.unwrap(), a == Undo),
            RemoveRegion => {
                let l = self.look(&s.unwrap());
                let id = l.picked.take();
                l.regions.retain(|r| Some(r.id) != id);
            }
            ClearRegions => {
                let l = self.look(&s.unwrap());
                l.regions.clear();
                l.picked = None;
                l.backdrop = None;
            }
            Find => {
                self.settings.layout.left = true;
                self.focus_filter = true;
            }
            Show(v) => {
                self.view = v;
                self.drag = None;
            }
            ZoomIn | ZoomOut => {
                let f = if a == ZoomIn { 1.25 } else { 0.8 };
                if self.view == View::Volume { self.camera.zoom = (self.camera.zoom * f).clamp(0.3, 30.0) } else { self.zoom *= f }
            }
            Fit => self.fit(),
            ActualSize => self.zoom = 1.0 / (self.fit_scale * ctx.pixels_per_point()),
            AutoRange => {
                let ranges: Vec<_> = self.thumbs.as_ref().map(|t| t.range.clone()).unwrap_or_default();
                for (c, r) in self.look(&s.unwrap()).channels.iter_mut().zip(ranges) {
                    c.auto = true;
                    if let Some(r) = r {
                        (c.lo, c.hi) = r;
                    }
                }
            }
            FullRange => {
                let s = s.unwrap();
                for (i, c) in self.look(&s).channels.iter_mut().enumerate() {
                    (c.auto, c.lo, c.hi) = (false, 0.0, s.get().full_scale(i) as f32);
                }
            }
            ScaleBar => self.settings.scale_bar ^= true,
            Use(t) => self.settings.tool = t,
            Play => self.toggle_play(self.current().is_some_and(|s| s.get().times() > 1)),
            Step(d) => self.step(d),
            First => self.step(isize::MIN / 2),
            Last => self.step(isize::MAX / 2),
            Left => self.settings.layout.left ^= true,
            Right => self.settings.layout.right ^= true,
            Bottom => self.settings.layout.bottom ^= true,
            FullScreen => {
                self.full ^= true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.full));
            }
            ResetLayout => {
                self.settings.layout = Layout::default();
                ctx.data_mut(|d| PANELS.iter().for_each(|p| d.remove::<egui::containers::panel::PanelState>(egui::Id::new(*p))));
            }
            ShowTab(t) => {
                self.settings.layout.tab = t;
                self.settings.layout.bottom = true;
            }
            FindBeads => self.find_beads(ctx),
            FollowBeads => self.follow_beads(ctx),
            RefCurves => self.references_from_curves(),
            RefPixel => self.reference_from_pixel(),
            RefFiles => self.references_from_files(),
            RefBrightest => self.references_brightest(ctx),
            RefFind => self.find_spectra(ctx, false),
            RefRefine => self.find_spectra(ctx, true),
            RefCount => self.count_spectra(ctx),
            RefClear => self.drop_references(),
            Unmix => self.unmix(ctx),
            SaveMaps => self.save_maps(),
            ClearBeads => drop(self.beads.remove(&s.unwrap())),
            Shortcuts => self.dialog = Some(Dialog::Shortcuts),
            ClearHistory => {
                self.forget();
                self.say("The lists of recent files, regions and names are cleared", false);
            }
            Licenses => self.dialog = Some(Dialog::Licenses),
            About => self.dialog = Some(Dialog::About),
        }
    }

    pub(super) fn keys(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() {
            return;
        }
        let typing = ctx.wants_keyboard_input();
        // arrows belong to a control that has the focus
        let focused = ctx.memory(|m| m.focused().is_some());
        for (a, m, k) in KEYS {
            let arrow = matches!(k, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown);
            if m == NONE && (typing || (arrow && focused)) && !matches!(k, Key::F1 | Key::F11) {
                continue;
            }
            // plain keys must not fire with Ctrl or Shift held
            if m == NONE && ctx.input(|i| i.modifiers.any()) && k != Key::Plus {
                continue;
            }
            if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k))) {
                self.run(a, ctx);
            }
        }
        if !typing && ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.full {
                self.run(FullScreen, ctx);
            } else if let Some(s) = self.current() {
                self.look(&s).picked = None;
                if let Some(b) = self.beads.get_mut(&s) {
                    b.picked = None;
                }
            }
        }
    }

    pub(super) fn item(&mut self, ui: &mut Ui, a: Action) {
        let ctx = ui.ctx().clone();
        let on = matches!(a, Show(_) | ScaleBar | Use(_) | Left | Right | Bottom | FullScreen) && self.is_on(a);
        if ui.add_enabled_ui(self.can(a), |ui| theme::menu_item(ui, on, a.label(), &a.keys(&ctx))).inner {
            self.run(a, &ctx);
        }
    }

    /// The action as a button with its name.
    pub(super) fn word(&mut self, ui: &mut Ui, a: Action) {
        let ctx = ui.ctx().clone();
        if ui.add_enabled(self.can(a), egui::Button::new(a.label()).min_size(egui::vec2(0.0, theme::CONTROL))).clicked() {
            self.run(a, &ctx);
        }
    }

    pub(super) fn tool(&mut self, ui: &mut Ui, a: Action) {
        let ctx = ui.ctx().clone();
        let keys = a.keys(&ctx);
        let tip = if keys.is_empty() { a.label().to_string() } else { format!("{} ({keys})", a.label()) };
        let r = ui.add_enabled_ui(self.can(a), |ui| theme::icon_button(ui, a.icon(), self.is_on(a), &tip)).inner;
        if r.clicked() {
            self.run(a, &ctx);
        }
    }
}
