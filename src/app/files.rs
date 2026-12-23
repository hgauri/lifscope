//! Opening files and the list of what is in them.
use super::action::CTRL_NAME;
use super::*;
use crate::theme::Icon;
use eframe::egui::{Align2, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::path::Path;

/// A file straight from a microscope rather than an image.
fn is_scan(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lif")) || crate::czi::is_czi(p)
}

/// The sample is written when it is asked for, and removed when the program ends.
pub(super) fn sample_path() -> PathBuf {
    std::env::temp_dir().join(concat!("LifScope ", env!("CARGO_PKG_VERSION"))).join("LifScope sample.lif")
}

enum Row {
    File(usize),
    Group(String),
    Series(SeriesRef, usize),
}

impl App {
    pub(super) fn open(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        for p in paths.iter().filter(|_| self.settings.remember) {
            self.forgotten.remove(p);
            self.settings.recent.retain(|r| r != p);
            self.settings.recent.insert(0, p.clone());
        }
        self.settings.recent.truncate(12);
        let (folders, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| p.is_dir());
        for f in folders {
            self.opening += 1;
            let (tx, ctx) = (self.news.0.clone(), ctx.clone());
            std::thread::spawn(move || {
                // next to microscope files the images are mostly exports of them
                let (scans, images) = (crate::lif::find_files(&f, is_scan), crate::pictures::find(&f));
                let _ = tx.send(if scans.is_empty() { News::Folder(f, images, 0) } else { News::Folder(f, scans, images.len()) });
                ctx.request_repaint();
            });
        }
        let (good, others): (Vec<_>, Vec<_>) = files.into_iter().partition(|p| is_scan(p) || crate::pictures::is_picture(p));
        if let Some(o) = others.first() {
            self.say(format!("{} is not a .lif, .czi, TIFF, PNG or JPEG file", name_of(o)), true);
        }
        self.load(crate::pictures::groups(good));
    }

    /// Read the headers in the background, in order. The files of a group are the channels of one series.
    pub(super) fn load(&mut self, paths: Vec<Vec<PathBuf>>) {
        let paths: Vec<Vec<PathBuf>> = paths.into_iter().filter(|p| !self.files.iter().any(|f| f.path == p[0])).collect();
        if paths.is_empty() {
            return;
        }
        self.opening += paths.len();
        let tx = self.news.0.clone();
        std::thread::spawn(move || {
            for p in paths {
                let r = if crate::pictures::is_picture(&p[0]) {
                    crate::pictures::open(&p)
                } else if crate::czi::is_czi(&p[0]) {
                    crate::czi::open(&p[0])
                } else {
                    Lif::open(&p[0])
                };
                if tx.send(News::Opened(p[0].clone(), r)).is_err() {
                    return;
                }
            }
        });
    }

    pub(super) fn open_files(&mut self, ctx: &egui::Context) {
        let start = self.settings.recent.first().and_then(|p| if p.is_dir() { Some(p.as_path()) } else { p.parent() }).map(Path::to_path_buf);
        let images = crate::pictures::ENDINGS;
        let all: Vec<&str> = ["lif", "czi"].into_iter().chain(images).collect();
        let mut d = rfd::FileDialog::new().add_filter("Microscope files and images", &all).add_filter("Leica image files", &["lif"]).add_filter("Zeiss image files", &["czi"]).add_filter("TIFF, PNG and JPEG", &images);
        if let Some(s) = start {
            d = d.set_directory(s);
        }
        if let Some(p) = d.pick_files() {
            self.open(p, ctx);
        }
    }

    pub(super) fn open_folder(&mut self, ctx: &egui::Context) {
        if let Some(p) = rfd::FileDialog::new().pick_folder() {
            self.open(vec![p], ctx);
        }
    }

    pub(super) fn open_sample(&mut self, ctx: &egui::Context) {
        let path = sample_path();
        if !path.exists()
            && let Err(e) = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| crate::sample::write(&path)) {
                return self.say(format!("The sample could not be written: {e}"), true);
            }
        self.load(vec![vec![path]]);
        ctx.request_repaint();
    }

    /// Forgets which files were opened and what was set in them. Files that are open now stay forgotten until they are opened again.
    pub(super) fn forget(&mut self) {
        self.settings.recent.clear();
        self.settings.compare.forget();
        self.kept.clear();
        self.forgotten = self.files.iter().map(|f| f.path.clone()).collect();
    }

    pub(super) fn recent_menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let mut open = None;
        ui.add_enabled_ui(!self.settings.recent.is_empty(), |ui| {
            let mark = egui::RichText::new(Icon::Check.glyph()).font(theme::icon_font(14.0)).color(Color32::TRANSPARENT);
            let more = egui::RichText::new(Icon::ChevronRight.glyph()).font(theme::icon_font(14.0));
            egui::containers::menu::SubMenuButton::from_button(egui::Button::new((mark, "Open recent")).right_text(more)).ui(ui, |ui| {
                for p in &self.settings.recent {
                    if ui.button(name_of(p)).on_hover_text(p.display().to_string()).clicked() {
                        open = Some(p.clone());
                    }
                }
            });
        });
        if let Some(p) = open {
            ui.close();
            self.open(vec![p], &ctx);
        }
    }

    /// Close one file, or all of them.
    pub(super) fn close(&mut self, file: Option<Arc<Lif>>) {
        let goes = |f: &Arc<Lif>| file.as_ref().is_none_or(|x| Arc::ptr_eq(x, f));
        self.keep();
        self.files.retain(|f| !goes(f));
        self.selected.retain(|s| !goes(&s.file));
        self.looks.retain(|s, _| !goes(&s.file));
        self.history.retain(|s, _| !goes(&s.file));
        self.told.retain(|s| !goes(&s.file));
        self.curves.retain(|k, _| !goes(&k.series.file));
        self.reference.take_if(|r| goes(&r.file));
        if self.selected.is_empty() {
            for (_, t, _) in self.planes.drain(..) {
                self.gpu.free(t.id);
            }
            for t in self.thumbs.take().into_iter().flat_map(|t| t.tex) {
                self.gpu.free(t.id);
            }
            if let Some((_, v)) = self.volume.take() {
                self.gpu.free_volume(v);
            }
            if let Some((_, t, _)) = self.band.take() {
                self.gpu.free(t.id);
            }
        }
        self.after_select();
    }

    fn rows(&self) -> Vec<Row> {
        let words: Vec<String> = self.filter.to_lowercase().split_whitespace().map(Into::into).collect();
        let mut rows = vec![];
        for (i, f) in self.files.iter().enumerate() {
            let name = f.file_name().to_lowercase();
            let hits: Vec<usize> = (0..f.series.len())
                .filter(|j| {
                    let s = &f.series[*j];
                    let path = s.path.to_lowercase();
                    self.kinds.is_none_or(|k| k == s.kind()) && words.iter().all(|w| path.contains(w) || name.contains(w))
                })
                .collect();
            let narrowed = !words.is_empty() || self.kinds.is_some();
            if hits.is_empty() && narrowed {
                continue;
            }
            // an image file is its only series
            let alone = f.picture && f.series.len() == 1;
            if !alone {
                rows.push(Row::File(i));
            }
            if self.folded.contains(&f.path) && !narrowed && !alone {
                continue;
            }
            let mut group = "";
            for j in hits {
                let s = &f.series[j];
                let g = s.path.rsplit_once('/').map_or("", |p| p.0);
                if g != group {
                    group = g;
                    if !g.is_empty() {
                        rows.push(Row::Group(g.replace('/', ", ")));
                    }
                }
                rows.push(Row::Series(SeriesRef { file: f.clone(), idx: j }, usize::from(!g.is_empty())));
            }
        }
        rows
    }

    pub(super) fn files_panel(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        theme::dock_title(ui, "Explorer", |ui| {
            if theme::icon_button(ui, Icon::FolderOpen, false, &format!("Open files ({CTRL_NAME}+O)")).clicked() {
                self.open_files(&ui.ctx().clone());
            }
        });
        egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 6, bottom: 6 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let r = ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Find a series").desired_width(f32::INFINITY).margin(vec2(8.0, 5.0)));
            if std::mem::take(&mut self.focus_filter) {
                r.request_focus();
            }
            kind_filter(ui, &mut self.kinds);
        });
        if let Some(s) = self.current() {
            let tall = ui.ctx().content_rect().height();
            egui::TopBottomPanel::bottom("metadata").resizable(true).default_height((tall * 0.3).clamp(150.0, 260.0)).height_range(60.0..=tall * 0.6).frame(egui::Frame::new()).show_inside(ui, |ui| {
                theme::dock_title(ui, "Metadata", |ui| {
                    if theme::icon_button(ui, Icon::Copy, false, "Copy the metadata").clicked() {
                        ui.ctx().copy_text(s.get().details.iter().map(|(k, v)| format!("{k}\t{v}\n")).collect());
                        self.say("Metadata copied", false);
                    }
                });
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 6, bottom: 8 }).show(ui, |ui| {
                        ui.spacing_mut().interact_size.y = 18.0;
                        egui::Grid::new("facts").num_columns(2).spacing([10.0, 3.0]).show(ui, |ui| {
                            for (k, v) in &s.get().details {
                                theme::hint(ui, k);
                                ui.add(egui::Label::new(egui::RichText::new(v).small()).wrap().selectable(true));
                                ui.end_row();
                            }
                        });
                    });
                });
            });
        }
        let rows = self.rows();
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, 24.0, rows.len(), |ui, range| {
            for row in &rows[range] {
                self.file_row(ui, row);
            }
            if self.opening > 0 {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.spinner();
                    theme::hint(ui, format!("Opening {}", self.opening));
                });
            } else if rows.is_empty() && !self.files.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    theme::hint(ui, "No series matches");
                });
            }
        });
    }

    fn file_row(&mut self, ui: &mut Ui, row: &Row) {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        let text = |x: f32, right: f32, t: &str, font: FontId, c: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(t.into(), font, c);
            job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(10.0));
            let g = p.layout_job(job);
            p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, c);
        };
        if resp.has_focus() {
            p.rect_stroke(r, 0.0, Stroke::new(1.0_f32, theme::ACCENT), egui::StrokeKind::Inside);
        }
        match row {
            Row::Group(name) => text(r.left() + 24.0, r.right() - 8.0, name, FontId::proportional(theme::SMALL), theme::MUTED),
            Row::File(i) => {
                let f = self.files[*i].clone();
                let shut = self.folded.contains(&f.path);
                if resp.hovered() {
                    p.rect_filled(r, 0.0, theme::HOVER);
                }
                theme::paint_icon(&p, if shut { Icon::ChevronRight } else { Icon::ChevronDown }, pos2(r.left() + 14.0, r.center().y), 14.0, theme::MUTED);
                text(r.left() + 26.0, r.right() - 8.0, &f.file_name(), theme::strong(theme::BODY), theme::TEXT);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::CollapsingHeader, true, f.file_name()));
                if resp.clicked() && !self.folded.remove(&f.path) {
                    self.folded.insert(f.path.clone());
                }
                let resp = resp.on_hover_text(f.path.display().to_string());
                resp.context_menu(|ui| self.file_items(ui, &f));
            }
            Row::Series(s, level) => {
                let at = self.selected.iter().position(|x| x == s);
                if at.is_some() || resp.hovered() {
                    p.rect_filled(r, 0.0, if at.is_some() { theme::SELECTED } else { theme::HOVER });
                }
                if let Some(l) = at.filter(|_| self.selected.len() > 1).and_then(|_| self.lines.iter().zip(&self.sources).find(|l| l.1.series == *s).map(|l| l.0)) {
                    p.rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, theme::rgb(l.color));
                }
                let alone = s.file.picture && s.file.series.len() == 1;
                let x = r.left() + if alone { 6.0 } else { 24.0 } + 10.0 * *level as f32;
                badge(&p, s.get(), pos2(x + 8.0, r.center().y));
                let count = match s.get().kind() {
                    Kind::Image => String::new(),
                    _ => s.get().planes().to_string(),
                };
                p.text(pos2(r.right() - 12.0, r.center().y), Align2::RIGHT_CENTER, &count, FontId::proportional(theme::SMALL), theme::MUTED);
                text(x + 24.0, r.right() - if count.is_empty() { 8.0 } else { 40.0 }, &if alone { s.file.file_name() } else { s.get().name.clone() }, FontId::proportional(theme::BODY), if at == Some(0) { Color32::WHITE } else { theme::TEXT });
                resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, at.is_some(), &s.get().name));
                if resp.clicked() {
                    let m = ui.input(|i| i.modifiers);
                    if m.shift && !self.selected.is_empty() { self.select_to(s) } else { self.select(s.clone(), m.command) }
                }
                let resp = if alone { resp.on_hover_text(s.file.path.display().to_string()) } else { resp };
                resp.context_menu(|ui| {
                    if at.is_none() && !self.selected.is_empty() && ui.button("Compare with the open series").clicked() {
                        ui.close();
                        self.select(s.clone(), true);
                    }
                    if ui.button("Use as background").clicked() {
                        ui.close();
                        self.reference = Some(s.clone());
                        self.settings.options.background = Background::Series;
                    }
                    if alone {
                        self.file_items(ui, &s.file);
                    }
                });
            }
        }
    }

    /// Everything of the same kind between the one selected last and this one.
    fn select_to(&mut self, s: &SeriesRef) {
        let all: Vec<SeriesRef> = self.rows().into_iter().filter_map(|r| if let Row::Series(s, _) = r { Some(s) } else { None }).collect();
        let at = |s: &SeriesRef| all.iter().position(|x| x == s);
        let (Some(a), Some(b)) = (self.selected.last().and_then(at), at(s)) else { return self.select(s.clone(), true) };
        let kind = self.selected[0].get().kind();
        let between: Vec<&SeriesRef> = if a <= b { all[a..=b].iter().collect() } else { all[b..=a].iter().rev().collect() };
        for x in between {
            if x.get().kind() == kind && !self.selected.contains(x) {
                self.selected.push(x.clone());
            }
        }
        self.after_select();
    }

    fn file_items(&mut self, ui: &mut Ui, f: &Arc<Lif>) {
        if ui.button("Copy file path").clicked() {
            ui.ctx().copy_text(f.path.display().to_string());
            ui.close();
        }
        if ui.button("Close file").clicked() {
            ui.close();
            self.close(Some(f.clone()));
        }
    }

    pub(super) fn welcome(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let r = ui.available_rect_before_wrap();
        let w = 460.0f32.min(r.width() - 40.0);
        let area = Rect::from_center_size(r.center() - vec2(0.0, 20.0), vec2(w, 280.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.label(egui::RichText::new("No file open").font(theme::strong(theme::TITLE)));
            theme::hint(ui, "Open Leica .lif files, Zeiss .czi files, TIFF stacks, PNG or JPEG images, or drop files or folders here.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for a in [Action::OpenFiles, Action::OpenFolder, Action::Sample] {
                    if ui.button(a.label()).clicked() {
                        self.run(a, &ctx);
                    }
                }
                if self.opening > 0 {
                    ui.spinner();
                }
            });
            if self.settings.recent.is_empty() {
                return;
            }
            theme::heading(ui, "Recent");
            let mut open = None;
            for p in self.settings.recent.iter().take(6) {
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(name_of(p)).frame_when_inactive(false)).clicked() {
                        open = Some(p.clone());
                    }
                    ui.add(egui::Label::new(egui::RichText::new(p.parent().map_or(String::new(), |d| d.display().to_string())).small().color(theme::MUTED)).truncate());
                });
            }
            if let Some(p) = open {
                self.open(vec![p], &ctx);
            }
        });
    }
}

pub(super) fn name_of(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into())
}

/// The mark of a series' kind; a lambda scan shows the bands it covers.
pub(super) fn badge(p: &egui::Painter, s: &Series, centre: egui::Pos2) {
    let bands = if s.kind() == Kind::Lambda { s.axis_values() } else { vec![] };
    theme::paint_kind(p, s.kind(), bands.first().zip(bands.last()).map(|(a, b)| (*a, *b)), centre);
}

fn kind_name(k: Option<Kind>) -> &'static str {
    match k {
        None => "All kinds",
        Some(Kind::Lambda) => "Lambda scans",
        Some(Kind::Stack) => "Z-stacks",
        Some(Kind::Time) => "Time series",
        Some(Kind::Image) => "Single images",
    }
}

/// Which kinds the list shows. The open menu doubles as the key to the marks.
fn kind_filter(ui: &mut Ui, value: &mut Option<Kind>) {
    let mark = |ui: &Ui, r: Rect, k: Option<Kind>| {
        if let Some(k) = k {
            theme::paint_kind(ui.painter(), k, None, pos2(r.left() + 16.0, r.center().y));
        }
    };
    // room for the mark in front of the name
    let label = |k: Option<Kind>| if k.is_some() { format!("       {}", kind_name(k)) } else { kind_name(k).into() };
    let now = *value;
    let r = egui::ComboBox::from_id_salt("kinds")
        .width(ui.available_width() - 2.0)
        .truncate()
        .icon(|ui, r, _, _| theme::paint_icon(ui.painter(), Icon::ChevronDown, r.center(), 14.0, theme::MUTED))
        .selected_text(label(now))
        .show_ui(ui, |ui| {
            for k in [None, Some(Kind::Lambda), Some(Kind::Stack), Some(Kind::Time), Some(Kind::Image)] {
                let r = ui.selectable_value(value, k, label(k)).rect;
                mark(ui, r, k);
            }
        });
    mark(ui, r.response.rect, now);
    r.response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, kind_name(now)));
}
