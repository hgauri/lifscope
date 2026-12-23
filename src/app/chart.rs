//! A plain graph and a sortable table, for the analyses that have no image strip to line up with.
use super::*;
use crate::export::{Labels, y_range};
use crate::math::{fmt, ticks};
use eframe::egui::{Align, Align2, FontId, Layout as Flow, Rect, Sense, Stroke, Ui, pos2, vec2};
use egui_extras::{Column, TableBuilder};

#[derive(Clone, PartialEq)]
pub(super) enum Cell {
    Text(String),
    Num(f64),
}

impl From<&str> for Cell {
    fn from(s: &str) -> Cell {
        Cell::Text(s.into())
    }
}

pub(super) struct Row {
    pub cells: Vec<Cell>,
    pub color: Option<Color32>,
    /// Whether it counts; None where rows cannot be switched off.
    pub on: Option<bool>,
}

/// A table as it is shown, copied and saved. The first column names the row.
#[derive(Default)]
pub(super) struct Sheet {
    pub head: Vec<String>,
    pub rows: Vec<Row>,
}

impl Sheet {
    pub fn text(&self, sep: char) -> String {
        let q = |s: &str| if sep == ',' { profile::quote(s) } else { s.replace(['\t', '\n', '\r'], " ") };
        let line = |v: Vec<String>| v.join(&sep.to_string()) + "\n";
        let rows = self.rows.iter().filter(|r| r.on != Some(false)).map(|r| {
            line(r.cells.iter().map(|c| match c {
                Cell::Text(t) => q(t),
                Cell::Num(v) if v.is_finite() => format!("{v}"),
                Cell::Num(_) => String::new(),
            }).collect())
        });
        std::iter::once(line(self.head.iter().map(|h| q(h)).collect())).chain(rows).collect()
    }
}

pub(super) enum Hit {
    Row(usize),
    Switch(usize),
}

/// What an analysis has on show, so that saving and copying take exactly that.
#[derive(Default)]
pub(super) struct Shown {
    pub lines: Vec<Line>,
    pub labels: Labels,
    pub sd: bool,
    pub sheet: Sheet,
}

/// Draws a table; the answer is the row that was clicked, or whose eye was.
pub(super) fn sheet(ui: &mut Ui, id: &str, t: &Sheet, sort: &mut Option<(usize, bool)>, picked: Option<usize>) -> Option<Hit> {
    let full = ui.available_rect_before_wrap();
    // columns with nothing in them only take room
    let used: Vec<usize> = (0..t.head.len()).filter(|c| t.rows.iter().any(|r| !matches!(&r.cells[*c], Cell::Text(s) if s.is_empty()) && !matches!(r.cells[*c], Cell::Num(v) if !v.is_finite()))).collect();
    let words = |c: usize| t.rows.iter().any(|r| matches!(&r.cells[c], Cell::Text(s) if !s.is_empty()));
    let mut order: Vec<usize> = (0..t.rows.len()).collect();
    if let Some((c, down)) = sort.filter(|s| s.0 < t.head.len()) {
        order.sort_by(|a, b| {
            let o = match (&t.rows[*a].cells[c], &t.rows[*b].cells[c]) {
                (Cell::Num(x), Cell::Num(y)) => x.total_cmp(y),
                (Cell::Text(x), Cell::Text(y)) => crate::lif::natural_key(x).cmp(&crate::lif::natural_key(y)),
                (Cell::Num(_), _) => std::cmp::Ordering::Greater,
                _ => std::cmp::Ordering::Less,
            };
            if down { o.reverse() } else { o }
        });
    }
    let first = |r: &Row| 26.0 + if r.on.is_some() { 20.0 } else { 0.0 };
    let indent = t.rows.first().map_or(26.0, first);
    let mut hit = None;
    egui::ScrollArea::horizontal().id_salt((id, "across")).auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let wide = |s: &str, f: FontId| theme::size_of(ui.painter(), s, f).x;
        let widths: Vec<f32> = used
            .iter()
            .map(|c| {
                let longest = t.rows.iter().take(200).map(|r| if let Cell::Text(s) = &r.cells[*c] { wide(s, FontId::proportional(theme::BODY)) } else { 0.0 }).fold(0.0, f32::max);
                let title = wide(&t.head[*c], theme::strong(theme::SMALL)) + 24.0;
                if *c == 0 { (longest + indent + 14.0).clamp(110.0, 260.0) } else { title.max((longest + 24.0).min(200.0)).max(70.0) }
            })
            .collect();
        let mut b = TableBuilder::new(ui).id_salt((id, used.len())).striped(false).resizable(true).sense(Sense::click()).cell_layout(Flow::left_to_right(Align::Center)).max_scroll_height(f32::INFINITY).auto_shrink(false);
        for w in widths {
            b = b.column(Column::initial(w).at_least(60.0).clip(true));
        }
        b.header(24.0, |mut h| {
            for c in &used {
                h.col(|ui| {
                    let (r, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(r, 0.0, if resp.hovered() { theme::HOVER } else { theme::HEADER });
                    let (at, align) = if words(*c) { (r.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER) } else { (r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER) };
                    let g = p.text(at, align, &t.head[*c], theme::strong(theme::SMALL), theme::MUTED);
                    if let Some((_, down)) = sort.filter(|s| s.0 == *c) {
                        let x = if words(*c) { g.right() + 8.0 } else { g.left() - 8.0 };
                        let tri = if down { [vec2(-3.5, -2.0), vec2(3.5, -2.0), vec2(0.0, 3.0)] } else { [vec2(-3.5, 2.0), vec2(3.5, 2.0), vec2(0.0, -3.0)] };
                        p.add(egui::Shape::convex_polygon(tri.map(|d| pos2(x, r.center().y) + d).to_vec(), theme::ACCENT, Stroke::NONE));
                    }
                    if resp.on_hover_text("Click to sort").clicked() {
                        *sort = match *sort {
                            Some((x, false)) if x == *c => Some((x, true)),
                            Some((x, true)) if x == *c => None,
                            _ => Some((*c, false)),
                        };
                    }
                });
            }
        })
        .body(|body| {
            body.rows(22.0, order.len(), |mut line| {
                let i = order[line.index()];
                let row = &t.rows[i];
                let ink = if row.on == Some(false) { theme::DIM } else { theme::TEXT };
                for c in &used {
                    line.col(|ui| {
                        let r = ui.max_rect();
                        if picked == Some(i) {
                            ui.painter().rect_filled(r, 0.0, theme::SELECTED);
                        }
                        ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0_f32, theme::LINE));
                        if *c == 0 {
                            if let Some(on) = row.on {
                                let eye = Rect::from_min_size(r.min + vec2(6.0, 1.0), vec2(20.0, 20.0));
                                let resp = ui.interact(eye, ui.id().with(("eye", i)), Sense::click()).on_hover_text(if on { "Leave out" } else { "Include" });
                                let shade = if resp.hovered() { theme::TEXT } else { theme::MUTED };
                                theme::paint_icon(ui.painter(), if on { theme::Icon::Eye } else { theme::Icon::EyeOff }, eye.center(), 14.0, shade);
                                if resp.clicked() {
                                    hit = Some(Hit::Switch(i));
                                }
                            }
                            if let Some(color) = row.color {
                                ui.painter().rect_filled(Rect::from_center_size(r.left_center() + vec2(indent - 10.0, 0.0), vec2(8.0, 8.0)), 0.0, if row.on == Some(false) { theme::DIM } else { color });
                            }
                        }
                        match &row.cells[*c] {
                            Cell::Text(s) => {
                                ui.add_space(if *c == 0 { indent } else { 12.0 });
                                ui.add(egui::Label::new(egui::RichText::new(s).color(ink)).selectable(false).truncate());
                            }
                            // the table keeps every digit when it is copied or exported
                            Cell::Num(v) if v.is_finite() => drop(ui.painter().text(r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, if t.head[*c].starts_with("R²") { format!("{v:.4}") } else { fmt(*v) }, FontId::proportional(theme::BODY), ink)),
                            Cell::Num(_) => {}
                        }
                    });
                }
                if hit.is_none() && line.response().clicked() {
                    hit = Some(Hit::Row(i));
                }
            });
        });
    });
    ui.advance_cursor_after_rect(full);
    hit
}

/// Draws curves over a shared axis. `here` is marked by a line; the answer is the position clicked or dragged to.
/// Lines marked as derived are models: dashed and without points.
pub(super) fn graph(ui: &mut Ui, area: Rect, lines: &[Line], labels: &Labels, sd: bool, here: Option<f64>, probe: &mut Option<String>) -> Option<f64> {
    let small = FontId::proportional(theme::SMALL);
    let painter = ui.painter().clone();
    let named: Vec<&Line> = lines.iter().filter(|l| !l.label.is_empty()).collect();
    // the names in one or two rows on top
    let (mut x, mut y) = (area.left() + 58.0, area.top() + 10.0);
    let mut left_out = 0;
    for l in &named {
        let w = theme::size_of(&painter, &l.label, small.clone()).x + 34.0;
        if x + w > area.right() - 60.0 && x > area.left() + 60.0 {
            (x, y) = (area.left() + 58.0, y + 16.0);
        }
        if y > area.top() + 30.0 {
            left_out += 1;
            continue;
        }
        let bar = [pos2(x, y), pos2(x + 14.0, y)];
        let s = Stroke::new(2.0_f32, theme::rgb(l.color));
        if l.derived { theme::dashed(&painter, &bar, s) } else { painter.line_segment(bar, s); }
        painter.text(pos2(x + 20.0, y), Align2::LEFT_CENTER, &l.label, small.clone(), theme::TEXT);
        x += w;
    }
    if left_out > 0 {
        painter.text(pos2(area.right() - 8.0, area.top() + 26.0), Align2::RIGHT_CENTER, format!("{left_out} more"), small.clone(), theme::MUTED);
        y = area.top() + 26.0;
    }
    let top = if named.is_empty() { area.top() + 8.0 } else { y + 12.0 };
    let plot = Rect::from_min_max(pos2(area.left() + 58.0, top), pos2(area.right() - 14.0, area.bottom() - 36.0));
    if plot.width() < 40.0 || plot.height() < 30.0 {
        return None;
    }
    let (x0, x1) = lines.iter().flat_map(|l| &l.x).filter(|v| v.is_finite()).fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    let (x0, x1) = if x1 > x0 { (x0 - (x1 - x0) * 0.015, x1 + (x1 - x0) * 0.015) } else { (x0 - 1.0, x0 + 1.0) };
    let (y0, y1) = y_range(&lines.iter().collect::<Vec<_>>(), sd);
    let px = |v: f64| plot.left() + ((v - x0) / (x1 - x0)) as f32 * plot.width();
    let py = |v: f64| plot.bottom() - ((v - y0) / (y1 - y0)) as f32 * plot.height();
    painter.rect_filled(plot, 0.0, theme::FIELD);
    for t in ticks(x0, x1, (plot.width() / 70.0).max(4.0) as usize) {
        painter.vline(px(t), plot.y_range(), Stroke::new(1.0_f32, theme::LINE));
        painter.text(pos2(px(t), plot.bottom() + 4.0), Align2::CENTER_TOP, fmt(t), small.clone(), theme::MUTED);
    }
    for t in ticks(y0, y1, (plot.height() / 34.0).max(2.0) as usize) {
        painter.hline(plot.x_range(), py(t), Stroke::new(1.0_f32, theme::LINE));
        painter.text(pos2(plot.left() - 7.0, py(t)), Align2::RIGHT_CENTER, fmt(t), small.clone(), theme::MUTED);
    }
    painter.text(pos2(plot.center().x, area.bottom() - 3.0), Align2::CENTER_BOTTOM, &labels.x, small.clone(), theme::MUTED);
    let g = painter.layout_no_wrap(labels.y.clone(), small, theme::MUTED);
    painter.add(egui::epaint::TextShape::new(pos2(area.left() + 4.0, plot.center().y + g.size().x / 2.0), g, theme::MUTED).with_angle(-std::f32::consts::FRAC_PI_2));
    let clip = painter.with_clip_rect(plot);
    for l in lines.iter().filter(|l| sd && l.sd.len() == l.x.len()) {
        band(&clip, l, &px, &py);
    }
    for l in lines {
        let color = theme::rgb(l.color).gamma_multiply(if l.label.is_empty() { 0.4 } else { 1.0 });
        // a gap in the data stays a gap
        let mut run: Vec<Pos2> = vec![];
        for (x, y) in l.x.iter().zip(&l.y).chain(std::iter::once((&0.0, &f64::NAN))) {
            if x.is_finite() && y.is_finite() {
                run.push(pos2(px(*x), py(*y)));
            } else if !run.is_empty() {
                let pts = std::mem::take(&mut run);
                if l.derived {
                    theme::dashed(&clip, &pts, Stroke::new(1.6_f32, color));
                } else if pts.len() == 1 {
                    clip.circle_filled(pts[0], 2.5, color);
                } else {
                    clip.line(pts, Stroke::new(if l.label.is_empty() { 1.0_f32 } else { 1.8 }, color));
                }
            }
        }
    }
    if let Some(h) = here.filter(|h| (x0..=x1).contains(h)) {
        clip.vline(px(h), plot.y_range(), Stroke::new(1.2_f32, Color32::WHITE));
    }
    let resp = ui.interact(plot, ui.id().with(("graph", labels.x.as_str(), labels.y.as_str())), Sense::click_and_drag());
    let at = |p: Pos2| x0 + ((p.x - plot.left()) / plot.width()) as f64 * (x1 - x0);
    if let Some(p) = resp.hover_pos() {
        clip.vline(p.x, plot.y_range(), Stroke::new(1.0_f32, Color32::from_white_alpha(70)));
        let v = at(p);
        let values: Vec<String> = named.iter().take(12).filter_map(|l| Some(format!("{}: {}", l.label, fmt(crate::math::interp(v, &l.x, &l.y).filter(|y| y.is_finite())?)))).collect();
        *probe = Some(format!("{}: {}    {}", labels.x, fmt(v), values.join("    ")));
    }
    resp.interact_pointer_pos().map(at)
}

fn band(p: &egui::Painter, l: &Line, px: &dyn Fn(f64) -> f32, py: &dyn Fn(f64) -> f32) {
    let c = theme::rgb(l.color).gamma_multiply(0.2);
    let mut m = egui::Mesh::default();
    let mut joined = false;
    for i in 0..l.x.len() {
        if !(l.y[i].is_finite() && l.sd[i].is_finite()) {
            joined = false;
            continue;
        }
        let k = m.vertices.len() as u32;
        m.colored_vertex(pos2(px(l.x[i]), py(l.y[i] + l.sd[i])), c);
        m.colored_vertex(pos2(px(l.x[i]), py(l.y[i] - l.sd[i])), c);
        if joined {
            m.add_triangle(k - 2, k - 1, k);
            m.add_triangle(k - 1, k, k + 1);
        }
        joined = true;
    }
    p.add(egui::Shape::mesh(m));
}

/// A curve without the peak search and fits of the profile.
pub(super) fn line(label: impl Into<String>, color: [u8; 3], x: Vec<f64>, y: Vec<f64>) -> Line {
    let nan = f64::NAN;
    Line { label: label.into(), color, x, y, sd: vec![], peak: crate::math::Peak { pos: nan, height: nan, fwhm: nan, centroid: nan }, fit: None, derived: false, note: String::new() }
}

pub(super) fn labels(x: impl Into<String>, y: impl Into<String>) -> Labels {
    Labels { x: x.into(), y: y.into(), ..Labels::default() }
}
