//! Below the image: the profile, the results as a table, and what the program said.
use super::*;
use crate::theme::Icon;
use eframe::egui::{Align, Layout as Flow, RichText, Sense, Ui, vec2};
use egui_extras::{Column, TableBuilder};

impl App {
    pub(super) fn bottom_dock(&mut self, ui: &mut Ui, s: &SeriesRef) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut named = false;
        egui::Frame::new().fill(theme::HEADER).show(ui, |ui| {
            ui.set_height(theme::TOOL);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let failed = self.log.iter().filter(|m| m.error).count();
                let messages = if failed > 0 { format!("Messages ({failed} failed)") } else { "Messages".into() };
                let mut options = vec![(Tab::Profile, "Profile".to_string()), (Tab::Results, "Results".into()), (Tab::Messages, messages)];
                if self.view == View::Volume {
                    options.remove(0);
                }
                theme::tabs(ui, &mut self.settings.layout.tab, &options);
                ui.with_layout(Flow::right_to_left(Align::Center), |ui| {
                    ui.add_space(8.0);
                    let actions: &[Action] = match self.settings.layout.tab {
                        Tab::Profile => &[Action::SaveGraph, Action::SaveCurves, Action::CopyCurves],
                        Tab::Results => &[Action::SaveResults, Action::CopyResults],
                        Tab::Messages => &[],
                    };
                    for a in actions {
                        self.tool(ui, *a);
                    }
                    if self.settings.layout.tab == Tab::Profile {
                        ui.add_space(12.0);
                        ui.with_layout(Flow::left_to_right(Align::Center), |ui| {
                            ui.add_space(16.0);
                            named = self.legend(ui, s, 1);
                        });
                    }
                });
            });
        });
        match self.settings.layout.tab {
            Tab::Profile => self.graph_panel(ui, s, named),
            Tab::Results => self.results_table(ui, s),
            Tab::Messages => self.messages(ui),
        }
    }

    /// The table is the exported one, so what is read here is what is saved.
    fn results_table(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let full = ui.available_rect_before_wrap();
        let kind = s.get().kind();
        let unit = match kind {
            Kind::Lambda => " (nm)",
            Kind::Time => " (s)",
            Kind::Stack => " (µm)",
            Kind::Image => "",
        };
        let text = profile::peak_table(&self.lines, '\t');
        let mut rows = text.lines().map(|l| l.split('\t').collect::<Vec<_>>());
        let head = rows.next().unwrap_or_default();
        let mut rows: Vec<(Vec<&str>, Color32)> = rows
            .map(|r| {
                let c = self.lines.iter().find(|l| l.label == r[0]).map_or(theme::TEXT, |l| theme::rgb(l.color));
                (r, c)
            })
            .collect();
        if rows.is_empty() {
            egui::Frame::new().inner_margin(egui::Margin::same(12)).show(ui, |ui| theme::hint(ui, "No results yet. They appear once the curves are measured."));
            ui.advance_cursor_after_rect(full);
            return;
        }
        // columns with nothing in them only take room
        let used: Vec<usize> = (0..head.len()).filter(|c| rows.iter().any(|r| !r.0[*c].is_empty())).collect();
        if let Some((c, down)) = self.sort {
            rows.sort_by(|a, b| {
                let o = match (a.0[c].parse::<f64>(), b.0[c].parse::<f64>()) {
                    (Ok(x), Ok(y)) => x.total_cmp(&y),
                    _ => a.0[c].cmp(b.0[c]),
                };
                if down { o.reverse() } else { o }
            });
        }
        let words = |c: usize| c == 0 || c == 5;
        // the export has one heading for both kinds of fit; here only one of them is on show
        let short: [&str; 3] = if kind == Kind::Time { ["Time constant", "Half-time", "Amplitude"] } else { ["Fit centre", "Fit FWHM", "Fit area"] };
        let head: Vec<&str> = head.iter().enumerate().map(|(i, h)| if (6..9).contains(&i) { short[i - 6] } else { *h }).collect();
        let title = |c: usize| if matches!(c, 1 | 3 | 4 | 6 | 7) { format!("{}{unit}", head[c]) } else { head[c].to_string() };
        egui::ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let widths: Vec<f32> = used.iter().map(|c| if *c == 0 { 140.0 } else { (theme::size_of(ui.painter(), &title(*c), theme::strong(theme::SMALL)).x + 24.0).max(if *c == 5 { 94.0 } else { 70.0 }) }).collect();
            let mut t = TableBuilder::new(ui).id_salt(("results", used.len())).striped(false).resizable(true).sense(Sense::hover()).cell_layout(Flow::left_to_right(Align::Center)).max_scroll_height(f32::INFINITY).auto_shrink(false);
            for w in widths {
                t = t.column(Column::initial(w).at_least(60.0).clip(true));
            }
            t.header(24.0, |mut h| {
                for c in &used {
                    h.col(|ui| {
                        let (r, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click());
                        let p = ui.painter();
                        p.rect_filled(r, 0.0, if resp.hovered() { theme::HOVER } else { theme::HEADER });
                        let sorted = self.sort.filter(|s| s.0 == *c);
                        let (at, align) = if words(*c) { (r.left_center() + vec2(12.0, 0.0), egui::Align2::LEFT_CENTER) } else { (r.right_center() - vec2(12.0, 0.0), egui::Align2::RIGHT_CENTER) };
                        let g = p.text(at, align, title(*c), theme::strong(theme::SMALL), theme::MUTED);
                        if let Some((_, down)) = sorted {
                            let x = if words(*c) { g.right() + 8.0 } else { g.left() - 8.0 };
                            let tri = if down { [vec2(-3.5, -2.0), vec2(3.5, -2.0), vec2(0.0, 3.0)] } else { [vec2(-3.5, 2.0), vec2(3.5, 2.0), vec2(0.0, -3.0)] };
                            p.add(egui::Shape::convex_polygon(tri.map(|d| egui::pos2(x, r.center().y) + d).to_vec(), theme::ACCENT, egui::Stroke::NONE));
                        }
                        if resp.on_hover_text("Click to sort").clicked() {
                            self.sort = match self.sort {
                                Some((x, false)) if x == *c => Some((x, true)),
                                Some((x, true)) if x == *c => None,
                                _ => Some((*c, false)),
                            };
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(22.0, rows.len(), |mut row| {
                    let (cells, color) = &rows[row.index()];
                    for c in &used {
                        row.col(|ui| {
                            let r = ui.max_rect();
                            let p = ui.painter();
                            p.hline(r.x_range(), r.bottom(), egui::Stroke::new(1.0_f32, theme::LINE));
                            if *c == 0 {
                                p.rect_filled(egui::Rect::from_center_size(r.left_center() + vec2(16.0, 0.0), vec2(8.0, 8.0)), 0.0, *color);
                            }
                            if words(*c) {
                                ui.add_space(if *c == 0 { 26.0 } else { 12.0 });
                                ui.add(egui::Label::new(cells[*c]).truncate());
                            } else {
                                // the table keeps every digit when it is copied or exported
                                let v = cells[*c].parse::<f64>().map_or(String::new(), |v| if *c == 9 { format!("{v:.4}") } else { crate::math::fmt(v) });
                                p.text(r.right_center() - vec2(12.0, 0.0), egui::Align2::RIGHT_CENTER, v, egui::FontId::proportional(theme::BODY), theme::TEXT);
                            }
                        });
                    }
                });
            });
        });
        ui.advance_cursor_after_rect(full);
    }

    fn messages(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
            if self.log.is_empty() {
                return theme::hint(ui, "Nothing to report.");
            }
            egui::ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
                for m in &self.log {
                    ui.horizontal(|ui| {
                        let (icon, c) = if m.error { (Icon::TriangleAlert, theme::ERROR) } else { (Icon::Info, theme::MUTED) };
                        ui.label(RichText::new(icon.glyph()).font(theme::icon_font(14.0)).color(c));
                        let ago = m.at.elapsed().as_secs();
                        let (r, _) = ui.allocate_exact_size(vec2(78.0, 20.0), Sense::hover());
                        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, if ago < 60 { "Just now".into() } else { format!("{} min ago", ago / 60) }, egui::FontId::proportional(theme::SMALL), theme::MUTED);
                        ui.add(egui::Label::new(&m.text).selectable(true).wrap());
                    });
                }
            });
        });
        ui.advance_cursor_after_rect(full);
    }
}
