//! Below the image: the profile, the results as a table, the analyses, and what the program said.
use super::chart::{Cell, Row, Sheet, sheet};
use super::*;
use crate::theme::Icon;
use eframe::egui::{Align, Layout as Flow, RichText, Sense, Ui, vec2};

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
                let mut options = vec![(Tab::Profile, "Profile".to_string()), (Tab::Results, "Results".into()), (Tab::Compare, "Compare".into()), (Tab::Beads, "Beads".into()), (Tab::Messages, messages)];
                if s.get().kind() == Kind::Lambda || self.settings.layout.tab == Tab::Unmixing {
                    options.insert(4, (Tab::Unmixing, "Unmixing".into()));
                }
                if self.view == View::Volume {
                    options.remove(0);
                }
                theme::tabs(ui, &mut self.settings.layout.tab, &options);
                ui.with_layout(Flow::right_to_left(Align::Center), |ui| {
                    ui.add_space(8.0);
                    let actions: &[Action] = match self.settings.layout.tab {
                        Tab::Profile => &[Action::SaveGraph, Action::SaveCurves, Action::CopyCurves],
                        Tab::Results => &[Action::SaveResults, Action::CopyResults],
                        Tab::Compare => &[Action::SaveGraph, Action::SaveResults, Action::CopyResults],
                        Tab::Beads | Tab::Unmixing => &[Action::SaveGraph, Action::SaveCurves, Action::SaveResults, Action::CopyResults],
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
            Tab::Compare => self.compare_panel(ui, s),
            Tab::Beads => self.beads_panel(ui, s),
            Tab::Unmixing => self.unmixing_panel(ui, s),
            Tab::Messages => self.messages(ui),
        }
    }

    /// The table is the exported one, so what is read here is what is saved.
    fn results_table(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let unit = match s.get().unit() {
            "" => String::new(),
            u => format!(" ({u})"),
        };
        let text = profile::peak_table(&self.lines, '\t');
        let mut rows = text.lines().map(|l| l.split('\t').collect::<Vec<_>>());
        // the export has one heading for both kinds of fit; here only one of them is on show
        let short: [&str; 3] = if s.get().kind() == Kind::Time { ["Time constant", "Half-time", "Amplitude"] } else { ["Fit centre", "Fit FWHM", "Fit area"] };
        let titles = rows.next().unwrap_or_default();
        let head = titles.iter().enumerate().map(|(i, h)| {
            let h = if (6..9).contains(&i) { short[i - 6] } else { h };
            if matches!(i, 1 | 3 | 4 | 6 | 7) { format!("{h}{unit}") } else { h.to_string() }
        }).collect();
        let rows: Vec<Row> = rows
            .map(|r| Row {
                color: Some(self.lines.iter().find(|l| l.label == r[0]).map_or(theme::TEXT, |l| theme::rgb(l.color))),
                cells: r.iter().enumerate().map(|(i, c)| if matches!(i, 0 | 5 | 10) { Cell::from(*c) } else { Cell::Num(c.parse().unwrap_or(f64::NAN)) }).collect(),
                on: None,
            })
            .collect();
        if rows.is_empty() {
            let r = self.rest(ui);
            ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink(12.0)), |ui| theme::hint(ui, "No results yet. They appear once the curves are measured."));
            return;
        }
        sheet(ui, "results", &Sheet { head, rows }, &mut self.sort, None);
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
