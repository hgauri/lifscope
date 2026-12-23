//! Settings of the view and the graph, only those that apply to what is shown.
use super::*;
use crate::math::{IONS, fmt, line_area};
use crate::profile::Fitted;
use crate::theme::{Icon, section};
use eframe::egui::{Align2, FontId, Rect, Sense, Ui, vec2};

/// How a volume is drawn; the numbers are those of the shader.
pub(super) const RENDER: [(i32, &str); 4] = [(0, "Maximum intensity"), (1, "Mean intensity"), (2, "See-through"), (3, "Surface")];
/// Directions to look from: turn and tilt in degrees.
pub(super) const SIDES: [(&str, f32, f32); 4] = [("Front", 0.0, 0.0), ("Top", 0.0, -90.0), ("Side", 90.0, 0.0), ("Angled", 30.0, -25.0)];

impl App {
    pub(super) fn side_panel(&mut self, ui: &mut Ui, s: &SeriesRef) {
        ui.spacing_mut().item_spacing.y = 0.0;
        theme::dock_title(ui, "Properties", |_| {});
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - theme::LABEL - 86.0).max(60.0);
            let gap = |ui: &mut Ui| ui.spacing_mut().item_spacing.y = 4.0;
            let kind = s.get().kind();
            section(ui, if s.get().channels.len() > 1 { "Channels" } else { "Display" }, true, |ui| {
                gap(ui);
                self.channels(ui, s);
            });
            if self.view == View::Volume {
                return self.volume_settings(ui);
            }
            if self.view == View::Band {
                section(ui, "Projection", true, |ui| {
                    gap(ui);
                    self.band_settings(ui, s);
                });
            }
            section(ui, "Regions", true, |ui| self.regions(ui, s));
            let found = self.beads.get(s).map_or(String::new(), |b| format!("{} found", b.beads.found.len()));
            theme::section_with(ui, "Beads", &found, false, |ui| {
                gap(ui);
                self.bead_settings(ui, s);
            });
            section(ui, "Profile", true, |ui| {
                gap(ui);
                self.curve_settings(ui, s);
            });
            if kind != Kind::Image {
                section(ui, "Fit and compare", true, |ui| {
                    gap(ui);
                    self.fit_settings(ui, kind);
                });
            }
            if kind == Kind::Lambda {
                let on: Vec<&str> = self.settings.ions.iter().filter_map(|i| IONS.get(*i)).map(|i| i.0).collect();
                theme::section_with(ui, "Lanthanide lines", &on.join(", "), false, |ui| self.ion_settings(ui));
            }
            if kind != Kind::Image && !self.lines.is_empty() {
                section(ui, "Results", true, |ui| self.results(ui, s));
            }
        });
    }

    fn channels(&mut self, ui: &mut Ui, s: &SeriesRef) {
        // a projection gets its own range, and true colours their own colours too
        let band = self.view == View::Band;
        if band && self.looks[s].combine == Combine::Colour {
            return theme::hint(ui, "Every wavelength in its own colour, scaled to the brightest pixels.");
        }
        if self.view == View::Unmixed {
            return theme::hint(ui, "Amounts of the references, each scaled to its own brightest pixels. Choose what is shown in the Unmixing tab.");
        }
        let series = s.get().clone();
        let xs = series.axis_values();
        let wave = series.kind() == Kind::Lambda;
        let nm = if wave { xs[self.looks[s].k] } else { 550.0 };
        let many = series.channels.len() > 1;
        let ranges: Vec<_> = self.thumbs.as_ref().filter(|t| t.series == *s).map(|t| t.range.clone()).unwrap_or_default();
        let look = self.looks.get_mut(s).unwrap();
        let (k, t) = (look.k, look.t);
        let mut solo = None;
        for (i, c) in look.channels.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                if i > 0 {
                    ui.separator();
                }
                let table = lut::table(c.lut, nm);
                if many {
                    ui.horizontal(|ui| {
                        if theme::icon_button(ui, if c.on { Icon::Eye } else { Icon::EyeOff }, false, if c.on { "Hide this channel" } else { "Show this channel" }).clicked() {
                            c.on ^= true;
                        }
                        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                        ui.painter().rect_filled(r, 2.0, theme::rgb(table[if c.on { 230 } else { 90 }]));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let alone = look.solo.as_ref().is_some_and(|s| s.0 == i);
                            if theme::icon_button(ui, Icon::Focus, alone, if alone { "Show the other channels again" } else { "Show only this channel" }).clicked() {
                                solo = Some(i);
                            }
                            if let Some((a, b)) = series.channels[i].window {
                                theme::hint(ui, format!("{}–{} nm", fmt(a), fmt(b)));
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(egui::RichText::new(channel_name(&series, i)).color(if c.on { theme::TEXT } else { theme::MUTED })).truncate());
                            });
                        });
                    });
                    if !c.on {
                        return;
                    }
                }
                let names: Vec<(usize, &str)> = lut::NAMES.iter().copied().enumerate().filter(|(j, _)| if *j == lut::WAVELENGTH { wave } else { *j < lut::PHOTO || c.lut >= lut::PHOTO }).collect();
                if !band {
                    let full = series.full_scale(i) as f32;
                    let auto = ranges.get(i).copied().flatten();
                    let hist = self.planes.iter().rev().find(|p| p.0.series == *s && (p.0.ch, p.0.k, p.0.t) == (i, k, t)).map(|p| &p.2);
                    // most of the scale is empty in a dim image: the axis ends a little above its brightest pixels
                    let near = auto.map_or(full, |r| (r.1 * 1.5).min(full));
                    let axis = if c.hi > near { full } else { near };
                    if theme::histogram(ui, ui.id().with("range"), hist, axis, full, &mut c.lo, &mut c.hi, &table) {
                        c.auto = false;
                    }
                    let digits = if full > 2.0 { 0 } else { 3 };
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let speed = axis / 500.0;
                        let w = (ui.available_width() - 2.0 * theme::CONTROL - 12.0) / 2.0;
                        let a = theme::number(ui, w, egui::DragValue::new(&mut c.lo).range(0.0..=c.hi).speed(speed).max_decimals(digits).prefix("Min  ")).on_hover_text("Shown as black");
                        let b = theme::number(ui, w, egui::DragValue::new(&mut c.hi).range(c.lo..=full).speed(speed).max_decimals(digits).prefix("Max  ")).on_hover_text("Shown at full brightness");
                        c.auto &= !(a.changed() || b.changed());
                        if theme::icon_button(ui, Icon::Auto, c.auto, "Set the range from the images").clicked() {
                            c.auto = true;
                            if let Some(r) = auto {
                                (c.lo, c.hi) = r;
                            }
                        }
                        if theme::icon_button(ui, Icon::Reset, false, &format!("Full range, 0 to {}", fmt(full as f64))).clicked() {
                            (c.auto, c.lo, c.hi) = (false, 0.0, full);
                        }
                    });
                    if let Some(h) = hist {
                        let over = h.above(c.hi, full);
                        if h.saturated > 0.0 {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(Icon::TriangleAlert.glyph()).font(theme::icon_font(13.0)).color(theme::WARNING));
                                let (what, why) = if s.file.picture { ("the highest value", "The file can hold no higher number, so these pixels may have been brighter.") } else { ("detector maximum", "These pixels were brighter than the detector could count, so their values are too low.") };
                                ui.label(egui::RichText::new(format!("{} of pixels at {what}", share(h.saturated))).small().color(theme::WARNING)).on_hover_text(why);
                            });
                        }
                        if over > h.saturated {
                            theme::hint(ui, format!("{} brighter than Max, display only", share(over)));
                        }
                    }
                }
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(48.0, 14.0), Sense::hover());
                    for x in 0..48 {
                        ui.painter().rect_filled(Rect::from_min_size(r.min + vec2(x as f32, 0.0), vec2(1.5, r.height())), 0.0, theme::rgb(table[x * 255 / 47]));
                    }
                    theme::pick(ui, "lut", &mut c.lut, &names);
                });
            });
        }
        if let Some(i) = solo {
            match look.solo.take() {
                Some((j, before)) if i == j => look.channels.iter_mut().zip(before).for_each(|(c, on)| c.on = on),
                old => {
                    let before = old.map_or_else(|| look.channels.iter().map(|c| c.on).collect(), |o| o.1);
                    look.solo = Some((i, before));
                    look.channels.iter_mut().enumerate().for_each(|(j, c)| c.on = i == j);
                }
            }
        }
        // choosing channels by hand ends showing one alone
        look.solo.take_if(|s| look.channels.iter().enumerate().any(|(j, c)| c.on != (j == s.0)));
        if look.channels.iter().all(|c| !c.on) {
            look.channels[0].on = true;
        }
        if self.view == View::Volume {
            let place = Self::plane_name(&series, &xs, k);
            theme::hint(ui, format!("Histogram of the slice at {place}"));
        }
    }

    fn band_settings(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let look = self.looks.get_mut(s).unwrap();
        let mut options = vec![(Combine::Mean, "Mean"), (Combine::Sum, "Sum"), (Combine::Max, "Maximum")];
        if s.get().kind() == Kind::Lambda {
            options.push((Combine::Colour, "True colours"));
        } else if look.combine == Combine::Colour {
            look.combine = Combine::Mean;
        }
        theme::row(ui, "Method", |ui| theme::pick(ui, "combine", &mut look.combine, &options));
        theme::hint(ui, "Set the range below the image, or hold Shift and drag across the profile.");
    }

    fn regions(&mut self, ui: &mut Ui, s: &SeriesRef) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let px = s.get().pixel_um();
        let several = self.colours_by_curve(s);
        let look = self.looks.get_mut(s).unwrap();
        if look.regions.is_empty() {
            theme::hint(ui, "None. The profile covers the whole image. Drag on the image to measure a part of it.");
        }
        let size = |r: &Roi| {
            let (w, h) = ((r.x1 - r.x0) as f64, (r.y1 - r.y0) as f64);
            px.map_or(format!("{w} × {h} px"), |u| format!("{} × {} µm", fmt(w * u), fmt(h * u)))
        };
        let mut gone = None;
        for i in 0..look.regions.len() {
            let color = if several { Color32::WHITE } else { theme::rgb(look.color(look.regions[i].id)) };
            let r = &mut look.regions[i];
            let row = Rect::from_min_size(ui.cursor().min - vec2(12.0, 0.0), vec2(ui.available_width() + 24.0, theme::CONTROL));
            if look.picked == Some(r.id) {
                ui.painter().rect_filled(row, 0.0, theme::SELECTED);
            } else if ui.rect_contains_pointer(row) {
                ui.painter().rect_filled(row, 0.0, theme::HOVER);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if theme::icon_button(ui, if r.on { Icon::Eye } else { Icon::EyeOff }, false, if r.on { "Leave this region out" } else { "Measure this region" }).clicked() {
                    r.on ^= true;
                }
                let (area, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 28.0, theme::CONTROL), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, look.picked == Some(r.id), format!("Region {}", r.id)));
                let p = ui.painter();
                p.rect_filled(Rect::from_center_size(area.left_center() + vec2(9.0, 0.0), vec2(8.0, 8.0)), if r.roi.shape == Shape::Ellipse { 4.0 } else { 0.0 }, color);
                p.text(area.left_center() + vec2(20.0, 0.0), Align2::LEFT_CENTER, format!("Region {}", r.id), FontId::proportional(theme::BODY), if r.on { theme::TEXT } else { theme::MUTED });
                p.text(area.right_center() - vec2(4.0, 0.0), Align2::RIGHT_CENTER, size(&r.roi), FontId::proportional(theme::SMALL), theme::MUTED);
                if resp.clicked() {
                    look.picked = Some(r.id);
                }
                if theme::icon_button(ui, Icon::Close, false, "Remove (Delete)").clicked() {
                    gone = Some(r.id);
                }
            });
        }
        if let Some(id) = gone {
            look.regions.retain(|r| r.id != id);
        }
        if let (Some(b), Background::Region) = (look.backdrop, self.settings.options.background) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.add_space(28.0);
                let (area, _) = ui.allocate_exact_size(vec2(ui.available_width() - 28.0, theme::CONTROL), Sense::hover());
                let p = ui.painter();
                p.rect_filled(Rect::from_center_size(area.left_center() + vec2(9.0, 0.0), vec2(8.0, 8.0)), 0.0, theme::BACKDROP);
                p.text(area.left_center() + vec2(20.0, 0.0), Align2::LEFT_CENTER, "Background", FontId::proportional(theme::BODY), theme::TEXT);
                p.text(area.right_center() - vec2(4.0, 0.0), Align2::RIGHT_CENTER, size(&b), FontId::proportional(theme::SMALL), theme::MUTED);
                if theme::icon_button(ui, Icon::Close, false, "Remove the background region").clicked() {
                    look.backdrop = None;
                }
            });
        }
    }

    fn curve_settings(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let kind = s.get().kind();
        let o = &mut self.settings.options;
        theme::row(ui, "Background", |ui| {
            theme::pick(ui, "bg", &mut o.background, &[(Background::None, "None"), (Background::Minimum, "Subtract the lowest point"), (Background::Region, "Subtract a region"), (Background::Series, "Subtract a series")])
        });
        match o.background {
            Background::Region if self.looks[s].backdrop.is_none() => theme::hint(ui, "Hold Shift and drag on the image to mark the background."),
            Background::Series => match &self.reference {
                Some(r) => theme::hint(ui, format!("Background: {}", r.get().name)),
                None => theme::hint(ui, "Right-click a series in the list and choose Use as background."),
            },
            _ => {}
        }
        if kind == Kind::Image {
            return;
        }
        let mut scales = vec![(Scale::Raw, "As measured"), (Scale::Peak, "Peak = 1"), (Scale::Area, "Area = 1"), (Scale::Here, "Value shown = 1")];
        if kind == Kind::Time {
            scales.push((Scale::First, "First frame = 1"));
        } else if o.scale == Scale::First {
            o.scale = Scale::Raw;
        }
        theme::row(ui, "Scale", |ui| theme::pick(ui, "scale", &mut o.scale, &scales));
        ui.horizontal(|ui| {
            ui.checkbox(&mut o.smooth, "Smooth over");
            ui.add_enabled_ui(o.smooth, |ui| theme::number(ui, 80.0, egui::DragValue::new(&mut o.window).range(3..=31).speed(0.1).suffix(" points")));
            o.window |= 1;
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut o.sd, "Spread (±SD)").on_hover_text("Standard deviation of the pixels");
            ui.checkbox(&mut o.log, "Log scale");
        });
    }

    fn fit_settings(&mut self, ui: &mut Ui, kind: Kind) {
        let o = &mut self.settings.options;
        let fits: &[(Fit, &str)] = if kind == Kind::Time { &[(Fit::None, "None"), (Fit::Exponential, "Exponential")] } else { &[(Fit::None, "None"), (Fit::Gauss(1), "1 Gaussian"), (Fit::Gauss(2), "2 Gaussians"), (Fit::Gauss(3), "3 Gaussians")] };
        theme::row(ui, "Fit", |ui| theme::pick(ui, "fit", &mut o.fit, fits));
        if self.lines.iter().filter(|l| !l.derived).count() > 1 || o.compare != Compare::None {
            theme::row(ui, "Compare", |ui| theme::pick(ui, "compare", &mut o.compare, &[(Compare::None, "No"), (Compare::Difference, "First − second"), (Compare::Ratio, "First / second")]));
        }
    }

    fn ion_settings(&mut self, ui: &mut Ui) {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for (i, (ion, c, _)) in IONS.iter().enumerate() {
                    let on = self.settings.ions.contains(&i);
                    let text = egui::RichText::new(*ion).color(if on { theme::rgb(*c) } else { theme::MUTED });
                    if ui.add(egui::Button::new(text).selected(on).min_size(vec2(34.0, theme::CONTROL))).clicked() && !self.settings.ions.remove(&i) {
                        self.settings.ions.insert(i);
                    }
                }
            });
    }

    fn results(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let kind = s.get().kind();
        let own: Vec<&Line> = self.lines.iter().filter(|l| !l.derived).collect();
        if kind == Kind::Image || own.is_empty() {
            return;
        }
        let fact = |ui: &mut Ui, k: &str, v: String| {
            ui.horizontal(|ui| {
                theme::hint(ui, k);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.add(egui::Label::new(egui::RichText::new(v).small()).selectable(true)));
            });
        };
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.spacing_mut().interact_size.y = 18.0;
        let unit = match (s.get().unit(), kind) {
            ("", Kind::Time) => "frames",
            ("", _) => "planes",
            (u, _) => u,
        };
        let europium = self.settings.ions.contains(&2);
        for l in own {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(&l.label).color(theme::rgb(l.color)));
            fact(ui, "Highest", format!("{} at {} {unit}", fmt(l.peak.height), fmt(l.peak.pos)));
            if kind != Kind::Time && l.peak.fwhm.is_finite() {
                fact(ui, "Width at half height", format!("{} {unit}", fmt(l.peak.fwhm)));
            }
            match &l.fit {
                Some(Fitted::Gauss(g)) => {
                    for (i, p) in g.parts.iter().enumerate() {
                        fact(ui, &format!("Fit {}", i + 1), format!("{} {unit}, FWHM {} {unit}, area {}", fmt(p.centre), fmt(p.fwhm), fmt(p.area)));
                    }
                    fact(ui, "R²", format!("{:.4}", g.r2));
                }
                Some(Fitted::Exp(e)) => {
                    fact(ui, "Time constant", format!("{} {unit}", fmt(e.tau)));
                    fact(ui, "Half-time", format!("{} {unit}", fmt(e.half_time())));
                    fact(ui, "Final value", fmt(e.last));
                    fact(ui, "R²", format!("{:.4}", e.r2));
                }
                None => {}
            }
            if let (true, Some(a), Some(b)) = (europium && kind == Kind::Lambda, line_area(&l.x, &l.y, 615.0, 5.0), line_area(&l.x, &l.y, 592.0, 5.0))
                && b > 0.0 {
                    fact(ui, "Eu 615 / 592 nm", fmt(a / b));
                }
        }
    }

    fn volume_settings(&mut self, ui: &mut Ui) {
        let gap = |ui: &mut Ui| ui.spacing_mut().item_spacing.y = 4.0;
        section(ui, "Rendering", true, |ui| {
            gap(ui);
            let v = &mut self.settings.volume;
            theme::row(ui, "Method", |ui| theme::pick(ui, "mode", &mut v.mode, &RENDER));
            if v.mode == 2 {
                theme::row(ui, "Density", |ui| ui.add(egui::Slider::new(&mut v.density, 1.0..=200.0).logarithmic(true).max_decimals(0)));
            }
            if v.mode == 3 {
                theme::row(ui, "Threshold", |ui| ui.add(egui::Slider::new(&mut v.threshold, 0.02..=0.98).max_decimals(2))).on_hover_text("As a share of the display range");
            }
            ui.checkbox(&mut v.depth, "Colour by depth");
            if v.depth {
                let maps: Vec<(usize, &str)> = lut::MAPS.map(|i| (i, lut::NAMES[i])).collect();
                theme::row(ui, "Colours", |ui| theme::pick(ui, "map", &mut v.map, &maps));
            }
        });
        section(ui, "Camera", true, |ui| {
            gap(ui);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (name, yaw, pitch) in SIDES {
                    let on = (self.camera.yaw, self.camera.pitch) == (yaw, pitch);
                    if ui.add(egui::Button::new(name).selected(on)).clicked() {
                        (self.camera.yaw, self.camera.pitch) = (yaw, pitch);
                    }
                }
                if theme::icon_button(ui, Icon::Reset, false, "Reset the camera (F)").clicked() {
                    self.fit();
                }
            });
            theme::row(ui, "Perspective", |ui| ui.add(egui::Slider::new(&mut self.settings.volume.fov, 0.0..=70.0).max_decimals(0).suffix("°"))).on_hover_text("0° is a parallel projection, in which the scale bar holds at every depth");
            ui.checkbox(&mut self.spin, "Turn slowly");
        });
        section(ui, "Clipping", true, |ui| {
            gap(ui);
            let (mut a, mut b) = self.clip;
            theme::row(ui, "Front", |ui| ui.add(egui::Slider::new(&mut a, 0.0..=1.0).max_decimals(2)));
            theme::row(ui, "Back", |ui| ui.add(egui::Slider::new(&mut b, 0.0..=1.0).max_decimals(2)));
            self.clip = (a.min(0.99), b.max(a.min(0.99) + 0.01));
        });
        section(ui, "Overlays", true, |ui| {
            gap(ui);
            ui.checkbox(&mut self.settings.volume.frame, "Bounding box with side lengths");
            ui.checkbox(&mut self.settings.volume.axes, "Orientation axes");
            ui.checkbox(&mut self.settings.scale_bar, "Scale bar");
        });
    }
}

/// A share of the pixels, without rounding a few of them away to nothing.
fn share(v: f32) -> String {
    if v < 1e-4 { "Under 0.01 %".into() } else { format!("{:.2} %", v * 100.0) }
}
