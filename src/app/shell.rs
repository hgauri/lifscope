//! The frame around the image: menus, toolbar, status bar, dialogs, and which docks are open.
use super::action::{Action, CTRL_NAME, KEYS};
use super::*;
use crate::theme::Icon;
use eframe::egui::{Align, Layout as Flow, RichText, Ui, vec2};

/// Every resizable part, so that the layout can be put back.
pub(super) const PANELS: [&str; 5] = ["explorer", "metadata", "properties", "profile", "bars"];

const NOTICES: &str = include_str!("../../THIRD_PARTY_NOTICES.txt");

impl App {
    pub(super) fn menus(&mut self, ctx: &egui::Context) {
        use Action::*;
        egui::TopBottomPanel::top("menu").exact_height(TOOLROW).show_separator_line(false).frame(theme::bar(theme::PANEL)).show(ctx, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                let items = |app: &mut App, ui: &mut Ui, groups: &[&[Action]]| {
                    ui.set_min_width(240.0);
                    for (i, g) in groups.iter().enumerate() {
                        if i > 0 {
                            ui.separator();
                        }
                        g.iter().for_each(|a| app.item(ui, *a));
                    }
                };
                ui.menu_button("File", |ui| {
                    items(self, ui, &[&[OpenFiles, OpenFolder]]);
                    self.recent_menu(ui);
                    items(self, ui, &[&[Sample, CloseAll], &[SaveView, SaveStack, ExportMovie, ExportMany], &[SaveGraph, SaveGraphSvg, SaveCurves, SaveResults]]);
                    theme::menu_switch(ui, &mut self.settings.dark_figure, "Dark background in saved graphs");
                    ui.separator();
                    theme::menu_switch(ui, &mut self.settings.remember, "Remember files and regions");
                    items(self, ui, &[&[ClearHistory], &[Quit]]);
                });
                ui.menu_button("Edit", |ui| items(self, ui, &[&[Undo, Redo], &[CopyView, CopyCurves, CopyResults], &[RemoveRegion, ClearRegions], &[Find]]));
                ui.menu_button("View", |ui| items(self, ui, &[&[Show(View::Plane), Show(View::All), Show(View::Band), Show(View::Volume)], &[ZoomIn, ZoomOut, Fit, ActualSize], &[First, Step(-1), Step(1), Last, Play], &[ScaleBar, FullScreen]]));
                ui.menu_button("Image", |ui| {
                    items(self, ui, &[&[AutoRange, FullRange]]);
                    self.channel_menu(ui);
                });
                ui.menu_button("Analyze", |ui| items(self, ui, &[&[Use(Tool::Rect), Use(Tool::Ellipse), Use(Tool::Hand)], &[ShowTab(Tab::Profile), ShowTab(Tab::Results), ShowTab(Tab::Compare), ShowTab(Tab::Beads)], &[FindBeads, FollowBeads, ClearBeads], &[ShowTab(Tab::Unmixing), Unmix], &[ClearRegions]]));
                let volume = self.can(Show(View::Volume));
                ui.add_enabled_ui(volume, |ui| ui.menu_button("3D", |ui| self.volume_menu(ui)));
                ui.menu_button("Window", |ui| items(self, ui, &[&[Left, Right, Bottom], &[ShowTab(Tab::Messages)], &[FullScreen, ResetLayout]]));
                ui.menu_button("Help", |ui| items(self, ui, &[&[Shortcuts, Licenses, About]]));
            });
        });
    }

    fn channel_menu(&mut self, ui: &mut Ui) {
        let Some(s) = self.current().filter(|s| s.get().channels.len() > 1) else { return };
        ui.separator();
        for i in 0..s.get().channels.len() {
            let name = channel_name(s.get(), i);
            theme::menu_switch(ui, &mut self.look(&s).channels[i].on, &name);
        }
    }

    pub(super) fn volume_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(200.0);
        self.item(ui, Action::Show(View::Volume));
        ui.separator();
        for (m, name) in side::RENDER {
            if theme::menu_item(ui, self.settings.volume.mode == m, name, "") {
                self.settings.volume.mode = m;
                self.view = View::Volume;
            }
        }
        ui.separator();
        for (name, yaw, pitch) in side::SIDES {
            if theme::menu_item(ui, (self.camera.yaw, self.camera.pitch) == (yaw, pitch), &format!("{name} view"), "") {
                (self.camera.yaw, self.camera.pitch) = (yaw, pitch);
                self.view = View::Volume;
            }
        }
        if theme::menu_item(ui, false, "Reset camera", "") {
            self.fit();
        }
        ui.separator();
        theme::menu_switch(ui, &mut self.settings.volume.frame, "Bounding box");
        theme::menu_switch(ui, &mut self.settings.volume.axes, "Orientation axes");
        theme::menu_switch(ui, &mut self.spin, "Turn slowly");
    }

    pub(super) fn toolbar(&mut self, ctx: &egui::Context) {
        use Action::*;
        egui::TopBottomPanel::top("tools").exact_height(32.0).frame(theme::bar(theme::BAR)).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (i, group) in [&[OpenFiles, OpenFolder][..], &[SaveView, CopyView, SaveGraph, ExportMovie], &[Undo, Redo], &[Use(Tool::Hand), Use(Tool::Rect), Use(Tool::Ellipse), RemoveRegion], &[ZoomOut, ZoomIn, Fit, ActualSize], &[AutoRange]].iter().enumerate() {
                    if i > 0 {
                        theme::gap(ui);
                    }
                    for a in *group {
                        self.tool(ui, *a);
                        if *a == ZoomOut {
                            let z = self.percent(ui.ctx());
                            let (r, _) = ui.allocate_exact_size(vec2(50.0, theme::CONTROL), egui::Sense::hover());
                            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, z, egui::FontId::proportional(theme::SMALL), theme::TEXT);
                        }
                    }
                }
                ui.with_layout(Flow::right_to_left(Align::Center), |ui| {
                    for a in [FullScreen, Right, Bottom, Left] {
                        self.tool(ui, a);
                    }
                });
            });
        });
    }

    /// Screen pixels per image pixel.
    fn percent(&self, ctx: &egui::Context) -> String {
        match self.view {
            _ if self.current().is_none() => String::new(),
            View::Volume => format!("{:.1}×", self.camera.zoom),
            _ => format!("{:.0} %", self.fit_scale * self.zoom * ctx.pixels_per_point() * 100.0),
        }
    }

    pub(super) fn status(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status").exact_height(22.0).frame(theme::bar(theme::BAR)).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let small = |t: String| RichText::new(t).small().color(theme::MUTED);
                // what the image is, on the right; the first to go when there is no room is the least needed
                ui.with_layout(Flow::right_to_left(Align::Center), |ui| {
                    if let Some(s) = self.current() {
                        let series = s.get();
                        let (w, h) = series.size_px();
                        let c = &series.channels[0];
                        // what must not be missed stands first
                        for t in [series.damage().map(|_| "Damaged, partly black".to_string()), series.less.as_ref().map(|l| format!("Shown {l}"))].into_iter().flatten() {
                            ui.label(RichText::new(t).small().color(theme::WARNING));
                            ui.label(RichText::new(Icon::TriangleAlert.glyph()).font(theme::icon_font(14.0)).color(theme::WARNING));
                            theme::gap(ui);
                        }
                        let mut facts = vec![self.percent(ui.ctx())];
                        if let Some(px) = series.pixel_um() {
                            let z = series.dim(crate::lif::Z).and_then(|d| d.step_um());
                            facts.push(z.map_or(format!("{px:.3} µm/px"), |z| format!("{px:.3} × {px:.3} × {z:.3} µm/voxel")));
                        } else {
                            facts.push("no pixel size in the file".into());
                        }
                        facts.push(if c.float { "32-bit float".into() } else { format!("{}-bit", c.resolution) });
                        facts.push(format!("{w} × {h} px"));
                        for f in facts {
                            if ui.available_width() > 420.0 {
                                ui.label(small(f));
                                theme::gap(ui);
                            }
                        }
                    }
                    ui.with_layout(Flow::left_to_right(Align::Center), |ui| {
                        if let Some(p) = self.saving {
                            ui.add(egui::ProgressBar::new(p).desired_width(140.0).desired_height(12.0).fill(theme::ACCENT));
                            ui.label(small(format!("{} {:.0} %", self.job, p * 100.0)));
                            if ui.small_button("Cancel").clicked() {
                                self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                        } else if self.opening > 0 {
                            ui.add(egui::Spinner::new().size(14.0));
                            ui.label(small(format!("Opening {} files", self.opening)));
                        } else if let Some(p) = &self.probe {
                            ui.add(egui::Label::new(RichText::new(p).small().color(theme::TEXT)).truncate());
                        } else if let Some(m) = self.log.last().filter(|m| m.at.elapsed().as_secs() < 8) {
                            if m.error {
                                ui.label(RichText::new(Icon::TriangleAlert.glyph()).font(theme::icon_font(14.0)).color(theme::ERROR));
                            }
                            ui.add(egui::Label::new(small(m.text.clone())).truncate());
                            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                        } else {
                            let tip = match (self.current().is_some(), self.view, self.settings.tool) {
                                (false, ..) => "Open a .lif file, a .czi file or an image to begin",
                                (_, View::Volume, _) => "Drag to turn, Shift and drag to move, scroll to zoom",
                                (_, _, Tool::Hand) => "Drag to move the image, scroll to zoom",
                                _ => "Drag on the image to measure a region, Shift and drag to mark the background",
                            };
                            ui.add(egui::Label::new(small(tip.into())).truncate());
                        }
                    });
                });
            });
        });
    }

    /// Only errors come up over the image, and stay until they are read; the rest is said in the status bar.
    pub(super) fn notices(&mut self, ctx: &egui::Context) {
        let Some(text) = self.alert.clone() else { return };
        egui::Area::new("alert".into()).anchor(egui::Align2::CENTER_TOP, [0.0, 76.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).stroke(egui::Stroke::new(1.0_f32, theme::ERROR)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_max_width(560.0);
                    ui.label(RichText::new(Icon::TriangleAlert.glyph()).font(theme::icon_font(16.0)).color(theme::ERROR));
                    ui.add(egui::Label::new(text).wrap());
                    if theme::icon_button(ui, Icon::Close, false, "Close").clicked() {
                        self.alert = None;
                    }
                });
            });
        });
    }

    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(d) = self.dialog else { return };
        let r = egui::Modal::new("dialog".into()).frame(egui::Frame::popup(&ctx.style()).inner_margin(egui::Margin::same(16))).show(ctx, |ui| {
            let title = |ui: &mut Ui, t: &str| {
                ui.label(RichText::new(t).font(theme::strong(theme::TITLE)));
                ui.add_space(8.0);
            };
            match d {
                Dialog::Export => return self.export_dialog(ui),
                Dialog::Licenses => {
                    ui.set_width(720.0f32.min(ctx.content_rect().width() - 60.0));
                    title(ui, "Licenses of what LifScope is made with");
                    let lines: Vec<&str> = NOTICES.lines().collect();
                    let high = ui.text_style_height(&egui::TextStyle::Small);
                    egui::ScrollArea::vertical().max_height(ctx.content_rect().height() - 180.0).auto_shrink(false).show_rows(ui, high, lines.len(), |ui, range| {
                        for l in &lines[range] {
                            ui.add(egui::Label::new(RichText::new(*l).small()).truncate());
                        }
                    });
                }
                Dialog::About => {
                    ui.set_width(380.0);
                    title(ui, concat!("LifScope ", env!("CARGO_PKG_VERSION")));
                    ui.label("Viewer for Leica .lif files, Zeiss .czi files and image stacks: lambda scans, channels, z-stacks and time series.");
                    ui.add_space(4.0);
                    theme::hint(ui, "Files are only read. Contrast, colours and zoom change the display, never the recorded counts: curves, tables and TIFF exports use the counts as recorded.");
                    ui.add_space(4.0);
                    theme::hint(ui, "Icons: Lucide (ISC). Font: IBM Plex Sans (OFL). Colour maps: matplotlib. Help > Licenses has all of them.");
                }
                Dialog::Shortcuts => {
                    ui.set_width(820.0f32.min(ctx.content_rect().width() - 60.0));
                    title(ui, "Keyboard and mouse");
                    egui::ScrollArea::vertical().max_height(ctx.content_rect().height() - 180.0).show(ui, |ui| {
                        ui.spacing_mut().interact_size.y = 20.0;
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.columns(3, |c| {
                            let line = |ui: &mut Ui, what: &str, how: String| {
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(vec2(108.0, 20.0), egui::Sense::hover());
                                    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, how, egui::FontId::proportional(theme::SMALL), theme::MUTED);
                                    ui.add(egui::Label::new(what).truncate());
                                });
                            };
                            let mut all: Vec<Action> = vec![];
                            for (a, ..) in KEYS {
                                if all.iter().all(|b| b.label() != a.label()) {
                                    all.push(a);
                                }
                            }
                            let half = all.len().div_ceil(2);
                            for (i, a) in all.iter().enumerate() {
                                line(&mut c[i / half], a.label().trim_end_matches('…'), a.keys(ctx));
                            }
                            let click = format!("{CTRL_NAME}+click a series");
                            for (how, what) in [
                                ("Drag on image", "New region"),
                                ("Drag in region", "Move it"),
                                ("Drag a corner", "Resize it"),
                                ("Shift+drag", "Mark the background"),
                                ("Space+drag", "Move the image"),
                                ("Wheel", "Zoom at the pointer"),
                                ("Shift+wheel", "Previous or next image"),
                                ("Double-click", "Open from gallery, or fit"),
                                ("Right-click", "More actions"),
                                ("Click the graph", "Go to that point"),
                                ("Shift+drag graph", "Combine a range"),
                                (click.as_str(), "Compare it"),
                                ("Shift+click a series", "Compare all up to it"),
                                ("Drag in 3D", "Turn"),
                                ("Shift+drag in 3D", "Move"),
                            ] {
                                line(&mut c[2], what, how.into());
                            }
                        });
                    });
                }
            }
            ui.add_space(12.0);
            ui.with_layout(Flow::right_to_left(Align::Center), |ui| ui.button("Close").clicked()).inner
        });
        if r.inner || r.should_close() {
            self.dialog = None;
        }
    }
}
