//! Series and regions compared by one number each: the value of every curve at the plane shown.
use super::action::CTRL_NAME;
use super::chart::{Cell, Row, Sheet};
use super::*;
use crate::compare::{self, Bar, Chart, DARK, Ink, Item, PAPER, SCREEN, chart_svg, grouped};
use crate::math::{fmt, interp};
use eframe::egui::{Align, Layout as Flow, Rect, TextEdit, Ui, vec2};
use egui_extras::{Column, TableBuilder};
use std::collections::BTreeMap;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct CompareSettings {
    chart: Chart,
    /// Replicates put together.
    group: bool,
    /// What is drawn as a line across instead of as a bar.
    line: Option<String>,
    /// Groups and x values typed by hand, by name.
    groups: BTreeMap<String, String>,
    xs: BTreeMap<String, String>,
}

impl CompareSettings {
    /// Drops the names of series.
    pub fn forget(&mut self) {
        self.line = None;
        self.groups.clear();
        self.xs.clear();
    }
}

/// What the comparison has on show.
#[derive(Default)]
pub(super) struct Compared {
    /// What is drawn: the images, or their groups.
    bars: Vec<Item>,
    line: Option<Item>,
    y: String,
    /// Every image by itself, for the table that is saved next to the one of the groups.
    pub single: Sheet,
    /// The chart as painted, with the text it was made from.
    picture: Option<(String, egui::TextureHandle)>,
}

impl App {
    /// One item for every curve of the graph.
    fn items(&self, s: &SeriesRef) -> Vec<Item> {
        let o = &self.settings.compare;
        let here = s.get().axis_values()[self.looks[s].k];
        let channels: BTreeSet<usize> = self.sources.iter().map(|k| k.ch).collect();
        let mut out: Vec<Item> = vec![];
        for (l, k) in self.lines.iter().zip(&self.sources) {
            let series = k.series.get();
            let typed = |m: &BTreeMap<String, String>| m.get(&l.label).cloned();
            let group = typed(&o.groups).unwrap_or_else(|| {
                let g = compare::group_of(&series.name);
                if channels.len() > 1 { format!("{g}, {}", channel_name(series, k.ch)) } else { g }
            });
            let x = match typed(&o.xs) {
                Some(t) => t.trim().replace(',', ".").parse().ok(),
                None => compare::element(&series.name).map(|e| e.1),
            };
            let at = |v: &[f64]| if l.x.len() == 1 { v.first().copied() } else { interp(here, &l.x, v) }.unwrap_or(f64::NAN);
            out.push(Item { label: l.label.clone(), color: l.color, mean: at(&l.y), sd: at(&l.sd), x, group, values: vec![] });
        }
        if o.group {
            // the replicates of one group share a colour
            let mut names: Vec<String> = vec![];
            for i in &mut out {
                let at = names.iter().position(|n| *n == i.group).unwrap_or_else(|| {
                    names.push(i.group.clone());
                    names.len() - 1
                });
                i.color = theme::SERIES[at % theme::SERIES.len()];
            }
        }
        out
    }

    pub(super) fn compare_panel(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let items = self.items(s);
        self.shown.lines.clear();
        if items.len() < 2 {
            self.shown.sheet = Sheet::default();
            let r = self.rest(ui);
            ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink(14.0)), |ui| theme::hint(ui, &format!("Compare series or regions by one number each: the mean intensity of an image, or the value of a curve at the plane shown. Hold {CTRL_NAME} and click more series in the explorer, or draw more regions.")));
            return;
        }
        egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 5)).show(ui, |ui| {
            let o = &mut self.settings.compare;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                theme::words(ui, &mut o.chart.points, &[(false, "Bars"), (true, "Points")]);
                theme::gap(ui);
                ui.checkbox(&mut o.group, "Group replicates").on_hover_text("One bar for each group: the mean of its images. Images of the same element, or with the same name before the bracket, are one group until you type another.");
                if o.group {
                    ui.allocate_ui(vec2(150.0, theme::CONTROL), |ui| theme::pick(ui, "bars show", &mut o.chart.bar, &[(Bar::Sd, "SD of the images"), (Bar::Sem, "SEM of the images"), (Bar::None, "No error bars")])).response.on_hover_text("SD (n − 1): how much the replicates differ. SEM = SD / √n: how well their mean is known.");
                    ui.checkbox(&mut o.chart.dots, "Show each image");
                } else {
                    let mut on = o.chart.bar != Bar::None;
                    if ui.checkbox(&mut on, "SD of the pixels").changed() {
                        o.chart.bar = if on { Bar::Sd } else { Bar::None };
                    }
                }
                theme::gap(ui);
                ui.checkbox(&mut o.chart.by_value, "Place by x value").on_hover_text("Along an axis of numbers instead of side by side. Rare earths start with their ionic radius (Shannon, 3+, coordination number 9); any number can be typed in the table.");
                if o.chart.by_value {
                    theme::number_text(ui, 130.0, &mut o.chart.x, "Name of the x axis");
                }
                theme::gap(ui);
                ui.label("Line at");
                let mut at = o.line.as_ref().and_then(|n| items.iter().position(|i| i.label == *n));
                let names: Vec<(Option<usize>, &str)> = std::iter::once((None, "None")).chain(items.iter().enumerate().map(|(i, x)| (Some(i), x.label.as_str()))).collect();
                if ui.allocate_ui(vec2(150.0, theme::CONTROL), |ui| theme::pick(ui, "line at", &mut at, &names)).inner {
                    o.line = at.map(|i| items[i].label.clone());
                }
            });
        });
        self.take_comparison(s, &items);
        let area = self.rest(ui);
        let (left, right) = area.split_left_right_at_fraction(if area.width() > 700.0 { 0.58 } else { 0.5 });
        self.paint_chart(ui, left);
        ui.scope_builder(egui::UiBuilder::new().max_rect(right.shrink2(vec2(6.0, 0.0))), |ui| self.compare_table(ui, &items));
    }

    /// Works out what is drawn, and the tables to save.
    fn take_comparison(&mut self, s: &SeriesRef, items: &[Item]) {
        let o = &self.settings.compare;
        let mut bars = if o.group { grouped(items) } else { items.to_vec() };
        let line = o.line.as_ref().and_then(|n| items.iter().find(|i| i.label == *n)).map(|i| if o.group { &i.group } else { &i.label });
        let line = line.and_then(|n| bars.iter().position(|b| b.label == *n)).filter(|_| bars.len() > 1).map(|i| bars.remove(i));
        let place = Self::plane_name(s.get(), &s.get().axis_values(), self.looks[s].k);
        let y = Self::value_label(&self.settings.options);
        self.compared.y = if place.is_empty() { y.into() } else { format!("{y} at {place}") };
        let value = &self.compared.y;
        let head = |v: &[&str]| v.iter().map(|h| h.to_string()).collect::<Vec<_>>();
        let x = |i: &Item| Cell::Num(i.x.unwrap_or(f64::NAN));
        self.compared.single = Sheet {
            head: head(&["Name", "File", "Series", "Group", value, "SD of the pixels", "X value"]),
            rows: items
                .iter()
                .zip(&self.sources)
                .map(|(i, k)| Row { cells: vec![Cell::Text(i.label.clone()), Cell::Text(k.series.file.file_name()), Cell::Text(k.series.get().path.clone()), Cell::Text(i.group.clone()), Cell::Num(i.mean), Cell::Num(i.sd), x(i)], color: None, on: None })
                .collect(),
        };
        let groups = Sheet {
            head: head(&["Group", "n", value, "SD (n - 1)", "SEM", "X value", "Images"]),
            rows: line
                .iter()
                .chain(&bars)
                .map(|g| {
                    let of: Vec<&str> = items.iter().filter(|i| i.group == g.label && i.mean.is_finite()).map(|i| i.label.as_str()).collect();
                    Row { cells: vec![Cell::Text(g.label.clone()), Cell::Num(g.values.len() as f64), Cell::Num(g.mean), Cell::Num(g.sd), Cell::Num(g.sem()), x(g), Cell::Text(of.join("; "))], color: None, on: None }
                })
                .collect(),
        };
        self.shown.sheet = if o.group { groups } else { std::mem::take(&mut self.compared.single) };
        (self.compared.bars, self.compared.line) = (bars, line);
    }

    fn chart(&self, ink: &Ink, size: (f64, f64)) -> String {
        let mut o = self.settings.compare.chart.clone();
        if !self.settings.compare.group && o.bar == Bar::Sem {
            o.bar = Bar::Sd;
        }
        chart_svg(&self.compared.bars, self.compared.line.as_ref(), &o, &self.compared.y, ink, size)
    }

    /// The chart for a page, wider the more there is to show.
    pub(super) fn comparison_figure(&self) -> String {
        self.chart(if self.settings.dark_figure { &DARK } else { &PAPER }, ((60.0 + 38.0 * self.compared.bars.len() as f64).clamp(210.0, 520.0), 170.0))
    }

    fn paint_chart(&mut self, ui: &mut Ui, area: Rect) {
        // the same drawing as the saved one, with letters as large as those of the window
        let k = theme::SMALL as f64 / 8.0;
        let svg = self.chart(&SCREEN, ((area.width() as f64 / k).max(60.0).round(), (area.height() as f64 / k).max(50.0).round()));
        if self.compared.picture.as_ref().is_none_or(|p| p.0 != svg) {
            let ppp = ui.ctx().pixels_per_point();
            let Ok((w, h, rgba)) = crate::export::raster(&svg, (area.width() * ppp) as u32) else { return };
            let image = egui::ColorImage::from_rgba_premultiplied([w, h], &rgba);
            self.compared.picture = Some((svg, ui.ctx().load_texture("comparison", image, egui::TextureOptions::LINEAR)));
        }
        let t = &self.compared.picture.as_ref().unwrap().1;
        ui.painter().image(t.id(), area, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
    }

    /// Every image with its group and x value, which can be typed here.
    fn compare_table(&mut self, ui: &mut Ui, items: &[Item]) {
        let o = &mut self.settings.compare;
        let wide = ui.available_width();
        ui.spacing_mut().item_spacing.x = 6.0;
        let b = TableBuilder::new(ui).id_salt("compared").cell_layout(Flow::left_to_right(Align::Center)).auto_shrink(false).max_scroll_height(f32::INFINITY);
        let b = b.column(Column::remainder().at_least(90.0).clip(true)).column(Column::exact((wide * 0.24).clamp(70.0, 150.0))).column(Column::exact(64.0)).column(Column::exact(62.0)).column(Column::exact(58.0));
        b.header(24.0, |mut h| {
            for t in ["Name", "Group", "X value", "Value", "SD"] {
                h.col(|ui| drop(ui.label(egui::RichText::new(t).font(theme::strong(theme::SMALL)).color(theme::MUTED))));
            }
        })
        .body(|b| {
            b.rows(24.0, items.len(), |mut row| {
                let i = &items[row.index()];
                row.col(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 0.0, theme::rgb(i.color));
                    ui.add(egui::Label::new(&i.label).truncate());
                });
                let edit = |ui: &mut Ui, m: &mut BTreeMap<String, String>, auto: String| {
                    let mut t = m.get(&i.label).cloned().unwrap_or_default();
                    if ui.add(TextEdit::singleline(&mut t).hint_text(auto).desired_width(f32::INFINITY)).changed() {
                        // emptied, it is worked out from the name again
                        if t.is_empty() { m.remove(&i.label) } else { m.insert(i.label.clone(), t) };
                    }
                };
                row.col(|ui| edit(ui, &mut o.groups, i.group.clone()));
                row.col(|ui| edit(ui, &mut o.xs, i.x.map_or("none".into(), |x| x.to_string())));
                for v in [i.mean, i.sd] {
                    row.col(|ui| drop(ui.label(if v.is_finite() { fmt(v) } else { "–".into() })));
                }
            });
        });
    }

    pub(super) fn save_comparison(&mut self) {
        let Some(s) = self.current() else { return };
        let Some(p) = self.ask(&s, "_comparison", "Table", "csv") else { return };
        let write = |p: &std::path::Path, t: &Sheet| crate::keep::write_table(p, &t.text(','));
        let mut r = write(&p, &self.shown.sheet);
        if self.settings.compare.group {
            // the images behind the groups, next to it
            let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            r = r.and_then(|()| write(&super::batch::unused(p.parent().unwrap_or(std::path::Path::new("")), &format!("{stem}_images"), "csv"), &self.compared.single));
        }
        self.done(&p, r);
    }
}

impl App {
    #[cfg(any(debug_assertions, feature = "script"))]
    /// Scripted check: points, grouped, placed by value, line at.
    pub(super) fn demo_chart(&mut self, n: &[f32]) {
        let o = &mut self.settings.compare;
        (o.chart.points, o.group, o.chart.by_value) = (n[0] > 0.0, n[1] > 0.0, n[2] > 0.0);
        o.line = n.get(3).and_then(|i| self.lines.get(*i as usize)).map(|l| l.label.clone());
    }
}
