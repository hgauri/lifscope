//! The profile: a strip of all planes and the curves share one axis, so an image sits right above its point on the curve.
use super::*;
use crate::export::y_range;
use crate::gpu::Quad;
use crate::math::{fmt, ticks, wl_rgb};
use eframe::egui::{Align2, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use eframe::egui_glow::CallbackFn;

impl App {
    pub(super) fn graph_panel(&mut self, ui: &mut Ui, s: &SeriesRef, named: bool) {
        if !named {
            egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 2, bottom: 2 }).show(ui, |ui| self.legend(ui, s, 2));
        }
        let r = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(r); // or the panel shrinks to the legend
        if s.get().kind() == Kind::Image { self.bars(ui, r) } else { self.graph(ui, s, r) }
    }

    /// The curves by name with their main result. On more than the lines there are, the rest is named on hover.
    /// With a single line it is drawn only if every curve fits; the answer says whether it was.
    pub(super) fn legend(&self, ui: &mut Ui, s: &SeriesRef, lines: usize) -> bool {
        let (kind, unit) = (s.get().kind(), s.get().unit());
        if kind == Kind::Image {
            return true;
        }
        let font = FontId::proportional(theme::SMALL);
        let entries: Vec<(String, Color32)> = self
            .lines
            .iter()
            .map(|l| {
                let mut t = l.label.clone();
                match &l.fit {
                    Some(profile::Fitted::Exp(e)) => t += &format!(", half-time {} {}", fmt(e.half_time()), if unit.is_empty() { "frames" } else { unit }),
                    Some(profile::Fitted::Gauss(g)) => {
                        let most = g.parts.iter().map(|q| q.area).fold(0.0, f64::max);
                        let at: Vec<String> = g.parts.iter().filter(|p| p.area > 0.01 * most).map(|p| fmt(p.centre)).collect();
                        t += &format!(", fitted peak {} {unit}", at.join(" and "));
                    }
                    None if kind == Kind::Lambda && !l.derived => t += &format!(", peak {} nm", fmt(l.peak.pos)),
                    None => {}
                }
                (t, theme::rgb(l.color))
            })
            .collect();
        let wide = ui.available_width();
        let (mut x, mut row) = (0.0, 0);
        let mut at = vec![];
        for (t, _) in &entries {
            let whole = theme::size_of(ui.painter(), t, font.clone()).x + 24.0;
            if lines == 1 && x + whole > wide {
                return false;
            }
            let w = whole.min(wide - 90.0);
            if x > 0.0 && x + w > wide - if row + 1 == lines { 80.0 } else { 0.0 } && lines > 1 {
                (x, row) = (0.0, row + 1);
            }
            if row >= lines {
                break;
            }
            at.push(vec2(x, row as f32 * 18.0));
            x += w + 12.0;
        }
        let high = at.last().map_or(0.0, |a| a.y) + 18.0;
        let (r, resp) = ui.allocate_exact_size(vec2(wide, high), Sense::hover());
        let p = ui.painter();
        for ((t, c), d) in entries.iter().zip(&at) {
            let y = r.top() + d.y + 9.0;
            p.line_segment([pos2(r.left() + d.x, y), pos2(r.left() + d.x + 14.0, y)], Stroke::new(2.5_f32, *c));
            let mut job = egui::text::LayoutJob::simple_singleline(t.clone(), font.clone(), theme::TEXT);
            job.wrap = egui::text::TextWrapping::truncate_at_width(wide - d.x - 20.0);
            let g = p.layout_job(job);
            p.galley(pos2(r.left() + d.x + 20.0, y - g.size().y / 2.0), g, theme::TEXT);
        }
        if entries.len() > at.len() {
            p.text(r.right_bottom() - vec2(0.0, 9.0), Align2::RIGHT_CENTER, format!("{} more", entries.len() - at.len()), font, theme::MUTED);
            resp.on_hover_ui(|ui| {
                for (t, c) in &entries {
                    ui.colored_label(*c, t);
                }
            });
        }
        true
    }

    fn graph(&mut self, ui: &mut Ui, s: &SeriesRef, area: Rect) {
        let series = s.get().clone();
        let xs = series.axis_values();
        let n = xs.len();
        let kind = series.kind();
        let o = self.settings.options;
        let derived = self.lines.iter().any(|l| l.derived);
        let (left, right) = (62.0, if !derived { 18.0 } else { 58.0 });
        let inner = Rect::from_x_y_ranges(area.left() + left..=area.right() - right, area.top()..=area.bottom());
        // the axis covers every curve, with half a step at the ends for the strip
        let (mut x0, mut x1) = (xs[0].min(xs[n - 1]), xs[0].max(xs[n - 1]));
        for l in self.lines.iter().filter(|l| !l.derived) {
            x0 = x0.min(l.x[0]);
            x1 = x1.max(l.x[l.x.len() - 1]);
        }
        let half = if n > 1 { ((xs[n - 1] - xs[0]) / (n - 1) as f64).abs() / 2.0 } else { 0.5 };
        let (x0, x1) = (x0 - half, x1 + half);
        let px = |v: f64| inner.left() + ((v - x0) / (x1 - x0)) as f32 * inner.width();
        // positions can run downwards (a z-stack taken top to bottom); find the nearest one
        let nearest = |x: f32| {
            let v = x0 + ((x - inner.left()) / inner.width()) as f64 * (x1 - x0);
            (0..n).min_by(|a, b| (xs[*a] - v).abs().total_cmp(&(xs[*b] - v).abs())).unwrap_or(0)
        };

        let slot = inner.width() * (half * 2.0 / (x1 - x0)) as f32;
        let shape = series.size_px().0 as f32 / series.size_px().1 as f32;
        let every = ((30.0 / slot).ceil() as usize).max(1);
        let strip_h = (slot * every as f32 / shape).clamp(24.0, (area.height() * 0.24).clamp(24.0, 72.0).min((area.height() - 130.0).max(24.0)));
        let strip = Rect::from_min_size(pos2(inner.left(), area.top() + 4.0), vec2(inner.width(), strip_h));
        let ribbon = if kind == Kind::Lambda { 6.0 } else { 0.0 };
        let plot = Rect::from_min_max(pos2(inner.left(), strip.bottom() + 8.0), pos2(inner.right(), area.bottom() - 42.0 - ribbon));

        let resp = ui.interact(Rect::from_min_max(strip.min, pos2(plot.right(), area.bottom())), ui.id().with("graph"), Sense::click_and_drag());
        let shift = ui.input(|i| i.modifiers.shift);
        if let Some(p) = resp.interact_pointer_pos() {
            let k = nearest(p.x);
            let start = ui.input(|i| i.pointer.press_origin()).map_or(k, |p| nearest(p.x));
            let look = self.looks.get_mut(s).unwrap();
            if shift {
                look.band = (start.min(k), start.max(k));
                self.view = View::Band;
            } else {
                look.k = k;
                look.chosen = true;
            }
        }
        let look = self.looks[s].clone();
        let accent = self.accent(s);
        self.strip(ui, s, strip, slot, every, &|k| px(xs[k]), shape);
        let (own, other): (Vec<&Line>, Vec<&Line>) = self.lines.iter().partition(|l| !l.derived);

        let p = ui.painter().clone();
        let small = FontId::proportional(theme::SMALL);
        p.rect_filled(plot, 0.0, theme::FIELD);
        if self.view == View::Band {
            let (a, b) = (px(xs[look.band.0]).min(px(xs[look.band.1])), px(xs[look.band.0]).max(px(xs[look.band.1])));
            p.rect_filled(Rect::from_x_y_ranges(a - slot / 2.0..=b + slot / 2.0, strip.top()..=plot.bottom()), 0.0, Color32::from_white_alpha(26));
        }
        // the name of the plane shown takes the place of the ticks next to it
        let here = px(xs[look.k]);
        for t in ticks(x0, x1, (inner.width() / 90.0) as usize) {
            let x = px(t);
            p.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], Stroke::new(1.0_f32, theme::LINE));
            if self.view != View::Band && (x - here).abs() < 44.0 {
                continue;
            }
            p.text(pos2(x, plot.bottom() + ribbon + 4.0), Align2::CENTER_TOP, fmt(t), small.clone(), theme::MUTED);
        }
        p.text(pos2(inner.center().x, area.bottom() - 4.0), Align2::CENTER_BOTTOM, Self::axis_label(&series), small.clone(), theme::MUTED);
        if kind == Kind::Lambda {
            let m = (inner.width() / 4.0) as usize;
            for i in 0..m {
                let nm = x0 + (x1 - x0) * i as f64 / m as f64;
                p.rect_filled(Rect::from_min_size(pos2(inner.left() + 4.0 * i as f32, plot.bottom() + 1.0), vec2(4.5, ribbon - 1.0)), 0.0, theme::rgbf(wl_rgb(nm)));
            }
        }
        let clip = p.with_clip_rect(plot);
        if kind == Kind::Lambda {
            self.ion_marks(&clip, plot, &px);
        }
        let hover = resp.hover_pos().filter(|_| !resp.is_pointer_button_down_on()).map(|p| nearest(p.x));
        for (set, second) in [(&own, false), (&other, true)] {
            if set.is_empty() {
                continue;
            }
            let (mut y0, mut y1) = y_range(set, o.sd && !second);
            let log = o.log && !second;
            if log {
                let least = set.iter().flat_map(|l| &l.y).copied().filter(|v| *v > 0.0).fold(f64::MAX, f64::min);
                y1 = y1.max(1e-9);
                y0 = if least < y1 { least * 0.8 } else { y1 / 10.0 };
            }
            let py = |v: f64| {
                let f = if log { (v.max(y0) / y0).ln() / (y1 / y0).ln() } else { (v - y0) / (y1 - y0) };
                plot.bottom() - f as f32 * plot.height()
            };
            let marks = if log {
                let (a, b) = (y0.log10().floor() as i32, y1.log10().ceil() as i32);
                (a..=b).flat_map(|e| [1.0, 2.0, 5.0].map(|m| m * 10f64.powi(e))).filter(|v| *v >= y0 && *v <= y1).collect()
            } else {
                ticks(y0, y1, (plot.height() / 38.0).max(2.0) as usize)
            };
            for t in marks {
                let y = py(t);
                if second {
                    p.text(pos2(plot.right() + 7.0, y), Align2::LEFT_CENTER, fmt(t), small.clone(), theme::MUTED);
                } else {
                    p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0_f32, theme::LINE));
                    p.text(pos2(plot.left() - 7.0, y), Align2::RIGHT_CENTER, fmt(t), small.clone(), theme::MUTED);
                }
            }
            // every spread first, so that none covers a curve
            for l in set {
                self.spread(&clip, l, &px, &py, &o, set.len());
            }
            if let Some(k) = hover {
                for l in set {
                    if let Some(y) = crate::math::interp(xs[k], &l.x, &l.y).filter(|y| y.is_finite()) {
                        clip.circle_stroke(pos2(px(xs[k]), py(y)), 5.0, Stroke::new(1.5_f32, theme::rgb(l.color)));
                    }
                }
            }
            let name = if !second { Self::value_label(&o) } else if o.compare == Compare::Ratio { "Ratio" } else { "Difference" };
            let g = p.layout_no_wrap(name.into(), small.clone(), theme::MUTED);
            let at = pos2(if second { area.right() - 18.0 } else { area.left() + 6.0 }, plot.center().y + g.size().x / 2.0);
            p.add(egui::epaint::TextShape::new(at, g, theme::MUTED).with_angle(-std::f32::consts::FRAC_PI_2));
            for l in set {
                self.curve(&clip, l, &px, &py, plot, kind == Kind::Lambda && self.lines.len() == 1);
            }
        }
        // the plane shown, from its picture in the strip down to the axis
        let x = px(xs[look.k]);
        if self.view != View::Band {
            p.line_segment([pos2(x, strip.bottom()), pos2(x, plot.bottom())], Stroke::new(1.5_f32, accent));
            let text = Self::plane_name(&series, &xs, look.k);
            // on the axis, in place of the tick underneath
            let half = theme::size_of(&p, &text, theme::strong(theme::SMALL)).x / 2.0 + 6.0;
            let c = x.clamp(plot.left() + half, plot.right() - half);
            let y = plot.bottom() + ribbon + 3.0;
            p.rect_filled(Rect::from_x_y_ranges(c - half..=c + half, y..=y + 17.0), 3.0, theme::PANEL);
            p.text(pos2(c, y + 1.0), Align2::CENTER_TOP, &text, theme::strong(theme::SMALL), Color32::WHITE);
        }
        if let Some(k) = hover {
            let x = px(xs[k]);
            p.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], Stroke::new(1.0_f32, Color32::from_white_alpha(70)));
            // in the status bar, where it covers no data
            let values: Vec<String> = self.lines.iter().filter_map(|l| Some(format!("{}: {}", l.label, fmt(crate::math::interp(xs[k], &l.x, &l.y).filter(|y| y.is_finite())?)))).collect();
            self.probe = Some(format!("{}    {}", Self::plane_name(&series, &xs, k), values.join("    ")));
        }
        resp.context_menu(|ui| {
            ui.set_min_width(220.0);
            for a in [Action::CopyCurves, Action::SaveCurves, Action::SaveGraph, Action::SaveGraphSvg] {
                self.item(ui, a);
            }
            ui.separator();
            theme::menu_switch(ui, &mut self.settings.options.sd, "Spread (±SD)");
            theme::menu_switch(ui, &mut self.settings.options.log, "Log scale");
        });
    }

    /// Standard deviation of the pixels around the mean; fainter when several overlap.
    fn spread(&self, p: &egui::Painter, l: &Line, px: &dyn Fn(f64) -> f32, py: &dyn Fn(f64) -> f32, o: &Options, n: usize) {
        if !o.sd || l.sd.len() != l.x.len() {
            return;
        }
        let c = theme::rgb(l.color).gamma_multiply(if n > 1 { 0.12 } else { 0.22 });
        let edge = |up: f64| (0..l.x.len()).map(|i| pos2(px(l.x[i]), py(l.y[i] + up * l.sd[i]))).collect::<Vec<Pos2>>();
        let (top, low) = (edge(1.0), edge(-1.0));
        let mut m = egui::Mesh::default();
        for i in 0..top.len() {
            m.colored_vertex(top[i], c);
            m.colored_vertex(low[i], c);
            if i > 0 {
                let k = i as u32 * 2;
                m.add_triangle(k - 2, k - 1, k);
                m.add_triangle(k - 1, k, k + 1);
            }
        }
        p.add(egui::Shape::mesh(m));
        for e in [top, low] {
            p.line(e, Stroke::new(1.0_f32, theme::rgb(l.color).gamma_multiply(0.45)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn curve(&self, p: &egui::Painter, l: &Line, px: &dyn Fn(f64) -> f32, py: &dyn Fn(f64) -> f32, plot: Rect, by_wave: bool) {
        let color = theme::rgb(l.color);
        let pts: Vec<Pos2> = l.x.iter().zip(&l.y).filter(|v| v.1.is_finite()).map(|(x, y)| pos2(px(*x), py(*y))).collect();
        if l.derived {
            theme::dashed(p, &pts, Stroke::new(1.8_f32, color))
        } else {
            p.line(pts.clone(), Stroke::new(1.8_f32, color));
        }
        if let Some(f) = &l.fit {
            let (a, b) = (px(l.x[0]), px(l.x[l.x.len() - 1]));
            let n = 160;
            let at = |i: i32| l.x[0] + (l.x[l.x.len() - 1] - l.x[0]) * i as f64 / n as f64;
            let line: Vec<Pos2> = (0..=n).map(|i| pos2(a + (b - a) * i as f32 / n as f32, py(f.at(at(i))))).collect();
            // a lighter shade of the curve it belongs to
            theme::dashed(p, &line, Stroke::new(1.5_f32, theme::rgb(l.color.map(|c| c + (255 - c) / 5 * 2))));
        }
        if !l.derived && !pts.is_empty() && plot.width() / pts.len() as f32 > 9.0 {
            for (c, x) in pts.iter().zip(&l.x) {
                // a single spectrum carries its own wavelengths
                p.circle(*c, 3.6, if by_wave { theme::wave(*x) } else { color }, Stroke::new(1.0_f32, theme::FIELD));
            }
        }
    }

    fn ion_marks(&self, p: &egui::Painter, plot: Rect, px: &dyn Fn(f64) -> f32) {
        let mut last = [f32::MIN; 3];
        let mut marks: Vec<(f64, String, Color32)> = self
            .settings
            .ions
            .iter()
            .filter_map(|i| crate::math::IONS.get(*i))
            .flat_map(|(ion, c, lines)| lines.iter().map(move |(nm, level)| (*nm, format!("{ion} {level}"), theme::rgb(*c))))
            .collect();
        marks.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (nm, text, c) in marks {
            let x = px(nm);
            if !plot.x_range().contains(x) {
                continue;
            }
            theme::dashed(p, &[pos2(x, plot.top()), pos2(x, plot.bottom())], Stroke::new(1.0_f32, c.gamma_multiply(0.8)));
            // at the top, away from the feet of the peaks; left of its line where the graph ends
            let w = theme::size_of(p, &text, FontId::proportional(theme::SMALL)).x;
            let left = if x + w + 6.0 > plot.right() { x - w - 3.0 } else { x + 3.0 };
            if let Some(row) = (0..3).find(|r| last[*r] < left) {
                p.text(pos2(left, plot.top() + 3.0 + 15.0 * row as f32), Align2::LEFT_TOP, &text, FontId::proportional(theme::SMALL), c);
                last[row] = left + w + 8.0;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn strip(&mut self, ui: &Ui, s: &SeriesRef, strip: Rect, slot: f32, every: usize, x_of: &dyn Fn(usize) -> f32, shape: f32) {
        let look = self.looks[s].clone();
        let accent = self.accent(s);
        let xs = s.get().axis_values();
        let Some(th) = &self.thumbs else { return };
        if th.series != *s {
            return;
        }
        let every = every.next_multiple_of(th.every);
        let h = strip.height();
        let w = (slot * every as f32 - 2.0).min(h * shape).max(8.0);
        // fill the slot: cut the picture rather than leave a gap
        let cut = (w / (h * shape)).min(1.0);
        let src = [0.5 - cut / 2.0, 0.0, 0.5 + cut / 2.0, 1.0];
        let layers = th.layers();
        let mut quads: Vec<(usize, usize, Rect)> = vec![];
        let mut ks: Vec<usize> = (0..xs.len()).step_by(every).collect();
        let shown = look.k / th.every * th.every;
        if !ks.contains(&shown) {
            ks.push(shown); // drawn last, over its neighbours
        }
        for &k in &ks {
            let r = Rect::from_center_size(pos2(x_of(k), strip.center().y), vec2(w, h));
            for (c, _) in look.channels.iter().enumerate().filter(|(_, c)| c.on) {
                if th.ever[c * layers + k / th.every] {
                    quads.push((c, k, r));
                }
            }
        }
        let texs: Vec<_> = th.tex.iter().map(|t| (t.id, unit(t.kind))).collect();
        let step = th.every;
        let area = strip.expand2(vec2(w / 2.0 + 2.0, 0.0)).intersect(ui.clip_rect()); // must stay inside the window
        let mut last = usize::MAX;
        let quads: Vec<Quad> = quads
            .into_iter()
            .map(|(c, k, r)| {
                let ch = &look.channels[c];
                let f = |p: Pos2| [(p.x - area.left()) / area.width(), (p.y - area.top()) / area.height()];
                let (a, b) = (f(r.min), f(r.max));
                let add = last == k;
                last = k;
                Quad {
                    tex: texs[c].0,
                    lut: self.gpu.lut(ch.lut, xs[k]),
                    layer: (k / step) as u32,
                    dst: [a[0], a[1], b[0], b[1]],
                    src,
                    range: (ch.lo / texs[c].1, ch.hi / texs[c].1),
                    rgb: false,
                    add,
                }
            })
            .collect();
        ui.painter().add(egui::PaintCallback { rect: area, callback: Arc::new(CallbackFn::new(self.gpu.painter(quads))) });
        if self.view == View::Band {
            return;
        }
        let r = Rect::from_center_size(pos2(x_of(look.k), strip.center().y), vec2(w, h));
        ui.painter().rect_stroke(r, 0.0, Stroke::new(2.0_f32, accent), egui::StrokeKind::Outside);
    }

    /// A single image has no axis: the mean of every channel and region as bars.
    fn bars(&self, ui: &Ui, area: Rect) {
        let p = ui.painter().with_clip_rect(area);
        let font = FontId::proportional(theme::BODY);
        let n = self.lines.len().max(1);
        let h = ((area.height() - 30.0) / n as f32).min(30.0);
        let label = self.lines.iter().map(|l| theme::size_of(&p, &l.label, font.clone()).x).fold(60.0, f32::max).min(area.width() * 0.4);
        let left = area.left() + label + 28.0;
        let top = self.lines.iter().map(|l| l.y[0]).fold(1e-9, f64::max);
        for (i, l) in self.lines.iter().enumerate() {
            let y = area.top() + 12.0 + h * (i as f32 + 0.5);
            p.text(pos2(left - 10.0, y), Align2::RIGHT_CENTER, &l.label, font.clone(), theme::TEXT);
            let w = ((l.y[0] / top) as f32 * (area.right() - left - 150.0)).max(1.0);
            p.rect_filled(Rect::from_min_size(pos2(left, y - h * 0.3), vec2(w, h * 0.6)), 1.0, theme::rgb(l.color));
            p.text(pos2(left + w + 8.0, y), Align2::LEFT_CENTER, format!("{}  ± {}", fmt(l.y[0]), fmt(l.sd[0])), font.clone(), theme::MUTED);
        }
    }
}
