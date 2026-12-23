//! The image area: one image or all of them, regions drawn on them, and the volume.
use super::*;
use crate::gpu::{Quad, VolumeLook};
use crate::math::fmt;
use eframe::egui::{Align2, PointerButton, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use eframe::egui_glow::CallbackFn;

/// One image on screen: which channel (None: the ones switched on, laid over each other), which plane, and where.
struct Tile {
    ch: Option<usize>,
    k: usize,
    area: Rect,
}

/// Image pixels to screen; the same for every tile, so they zoom and move together.
#[derive(Clone, Copy)]
struct Place {
    scale: f32,
    centre: Vec2,
}

impl Place {
    fn screen(&self, area: Rect, p: Vec2) -> Pos2 {
        area.center() + (p - self.centre) * self.scale
    }
    fn image(&self, area: Rect, p: Pos2) -> Pos2 {
        ((p - area.center()) / self.scale + self.centre).to_pos2()
    }
}

/// Columns that make `n` tiles of a shape as large as possible.
fn columns(area: Vec2, n: usize, shape: f32) -> (usize, Vec2) {
    let mut best = (1, Vec2::ZERO);
    for c in 1..=n {
        let rows = n.div_ceil(c);
        let w = (area.x / c as f32).min(area.y / rows as f32 * shape);
        if w > best.1.x {
            best = (c, vec2(w, w / shape));
        }
    }
    best
}

impl App {
    fn tiles(&self, s: &SeriesRef, area: Rect) -> Vec<Tile> {
        let look = &self.looks[s];
        let series = s.get();
        if self.view != View::All {
            return vec![Tile { ch: None, k: look.k, area }];
        }
        let every = self.thumbs.as_ref().map_or(1, |t| t.every);
        let on = look.channels.iter().filter(|c| c.on).count();
        let mut what: Vec<(Option<usize>, usize)> = vec![];
        if series.planes() == 1 {
            what.extend((0..series.channels.len()).map(|c| (Some(c), 0)));
            if on > 1 {
                what.push((None, 0));
            }
        } else {
            what.extend((0..series.planes()).step_by(every).map(|k| (None, k)));
        }
        let (w, h) = series.size_px();
        let gap = 3.0;
        let (cols, size) = columns(area.size(), what.len(), w as f32 / h as f32);
        let rows = what.len().div_ceil(cols);
        let used = vec2(size.x * cols as f32, size.y * rows as f32);
        let start = area.min + (area.size() - used) / 2.0;
        what.into_iter()
            .enumerate()
            .map(|(i, (ch, k))| {
                let min = start + vec2((i % cols) as f32 * size.x, (i / cols) as f32 * size.y);
                Tile { ch, k, area: Rect::from_min_size(min, size).shrink(gap / 2.0) }
            })
            .collect()
    }

    /// The pictures of one tile, cut to the part in sight.
    fn quads(&mut self, s: &SeriesRef, tile: &Tile, place: Place, stage: Rect, out: &mut Vec<Quad>) {
        let series = s.get().clone();
        let (w, h) = series.size_px();
        let full = Rect::from_min_max(place.screen(tile.area, Vec2::ZERO), place.screen(tile.area, vec2(w as f32, h as f32)));
        let seen = full.intersect(tile.area).intersect(stage);
        if !seen.is_positive() {
            return;
        }
        let part = |outer: Rect, r: Rect| {
            let f = |p: Pos2| [(p.x - outer.left()) / outer.width(), (p.y - outer.top()) / outer.height()];
            let (a, b) = (f(r.min), f(r.max));
            [a[0], a[1], b[0], b[1]]
        };
        let (dst, src) = (part(stage, seen), part(full, seen));
        let look = self.looks[s].clone();
        if self.view == View::Band {
            let Some((key, tex, range)) = &self.band else { return };
            if key.series != *s {
                return;
            }
            let c = &look.channels[key.ch.min(look.channels.len() - 1)];
            let range = range.map_or((0.0, 1.0), |r| to_unit(tex, r));
            let mid = (series.axis_values()[key.from] + series.axis_values()[key.to]) / 2.0;
            let (id, rgb) = (tex.id, key.how == Combine::Colour);
            out.push(Quad { tex: id, lut: self.gpu.lut(c.lut, mid), layer: 0, dst, src, range, rgb, add: false });
            return;
        }
        if self.view == View::Unmixed {
            if let Some(t) = &self.mixer.tex {
                let tex = t.id;
                out.push(Quad { tex, lut: self.gpu.lut(0, 550.0), layer: 0, dst, src, range: (0.0, 1.0), rgb: true, add: false });
            }
            return;
        }
        let nm = if series.kind() == Kind::Lambda { series.axis_values()[tile.k] } else { 550.0 };
        let mut first = true;
        for (ch, c) in look.channels.iter().enumerate() {
            if tile.ch.map_or(!c.on, |t| t != ch) {
                continue;
            }
            let lut = self.gpu.lut(c.lut, nm);
            let sharp = self.planes.iter().rev().find(|(k, ..)| self.view == View::Plane && k.series == *s && k.ch == ch && k.k == tile.k && k.t == look.t);
            let (tex, layer) = match (sharp, &self.thumbs) {
                (Some((_, t, _)), _) => (t, 0),
                (None, Some(t)) if t.series == *s && t.ever[ch * t.layers() + tile.k / t.every] => (&t.tex[ch], (tile.k / t.every) as u32),
                _ => continue,
            };
            out.push(Quad { tex: tex.id, lut, layer, dst, src, range: to_unit(tex, (c.lo, c.hi)), rgb: false, add: !first });
            first = false;
        }
    }

    pub(super) fn image_stage(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let stage = ui.available_rect_before_wrap();
        self.stage = stage;
        let series = s.get().clone();
        let (w, h) = series.size_px();
        let size = vec2(w as f32, h as f32);
        let tiles = self.tiles(s, stage);
        let area = tiles[0].area;
        let fit = (area.width() / size.x).min(area.height() / size.y);
        // a small image may be shown smaller than the window, down to its own size on screen
        let least = if self.view == View::All { 1.0 } else { (1.0 / (fit * ui.ctx().pixels_per_point())).min(1.0) };
        let most = 64.0 / fit.min(1.0);
        self.zoom = self.zoom.clamp(least, most);
        self.fit_scale = fit;
        let mut place = Place { scale: fit * self.zoom, centre: self.centre.unwrap_or(size / 2.0) };
        let resp = ui.interact(stage, ui.id().with("stage"), Sense::click_and_drag());
        let under = |p: Pos2| tiles.iter().position(|t| t.area.contains(p));

        // zoom about the pointer; Shift + wheel steps through the planes
        if let Some(p) = resp.hover_pos() {
            let (scroll, pinch, shift) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.shift));
            if shift && ui.input(|i| i.raw_scroll_delta != Vec2::ZERO) {
                let d = ui.input(|i| i.raw_scroll_delta.x + i.raw_scroll_delta.y);
                self.step(if d > 0.0 { -1 } else { 1 });
            } else if let (false, Some(i)) = (shift, under(p)) {
                let k = pinch * (scroll.y / 240.0).exp();
                if k != 1.0 {
                    let at = place.image(tiles[i].area, p).to_vec2();
                    self.zoom = (self.zoom * k).clamp(least, most);
                    place.scale = fit * self.zoom;
                    place.centre = at - (p - tiles[i].area.center()) / place.scale;
                }
            }
        }
        self.pointer(ui, s, &resp, &tiles, &mut place, (w, h));
        // the image may not leave the view
        let half = area.size() / place.scale / 2.0;
        let keep = |c: f32, half: f32, n: f32| if half * 2.0 >= n { n / 2.0 } else { c.clamp(half, n - half) };
        place.centre = vec2(keep(place.centre.x, half.x, size.x), keep(place.centre.y, half.y, size.y));
        self.centre = (self.zoom > 1.0).then_some(place.centre);

        let mut quads = vec![];
        for t in &tiles {
            self.quads(s, t, place, stage, &mut quads);
        }
        let missing = quads.is_empty();
        ui.painter().add(egui::PaintCallback { rect: stage, callback: Arc::new(CallbackFn::new(self.gpu.painter(quads))) });
        if missing || (self.view == View::Band && self.band.as_ref().is_none_or(|b| b.0.series != *s)) {
            ui.put(Rect::from_center_size(stage.center(), vec2(28.0, 28.0)), egui::Spinner::new());
        }

        let look = self.looks[s].clone();
        let xs = series.axis_values();
        let accent = self.accent(s);
        let all = self.view == View::All;
        for t in &tiles {
            let p = ui.painter().with_clip_rect(t.area.intersect(stage));
            let at = if self.view == View::Band { look.band.0 } else { t.k };
            self.paint_beads(&p, s, at, &|v| place.screen(t.area, v), place.scale, all);
            self.paint_regions(&p, &look, self.colours_by_curve(s), t.area, place, all);
            if !all {
                self.paint_unmixed(&p, t.area, &|v| place.screen(t.area, v));
            }
            let text = match (self.view, t.ch) {
                (View::All, Some(c)) => channel_name(&series, c),
                (View::All, None) if series.planes() == 1 => "Overlay".into(),
                (View::Band | View::Unmixed, _) => String::new(),
                _ => Self::plane_name(&series, &xs, t.k),
            };
            if !text.is_empty() && (!all || t.area.width() > 44.0) {
                let tiny = t.area.width() < 100.0;
                let size = if tiny { 10.0 } else if all { 12.0 } else { theme::BODY };
                let r = theme::on_image(&p, t.area.min + if tiny { vec2(5.0, 1.0) } else { vec2(10.0, 6.0) }, Align2::LEFT_TOP, &text, size);
                if !all && series.kind() == Kind::Lambda {
                    p.rect_filled(Rect::from_min_size(r.left_bottom() + vec2(-5.0, 1.0), vec2(r.width() + 10.0, 3.0)), 0.0, accent);
                }
            }
            if all && t.k == look.k && t.ch.is_none() && series.planes() > 1 {
                ui.painter().rect_stroke(t.area, 0.0, Stroke::new(2.0_f32, accent), StrokeKind::Outside);
            }
        }
        if self.view == View::Band {
            let (a, b) = look.band;
            let how = match look.combine {
                Combine::Mean => "Mean of",
                Combine::Sum => "Sum of",
                Combine::Max => "Maximum of",
                Combine::Colour => "True colours of",
            };
            theme::on_image(ui.painter(), stage.min + vec2(10.0, 6.0), Align2::LEFT_TOP, &format!("{how} {} to {}", Self::plane_name(&series, &xs, a), Self::plane_name(&series, &xs, b)), theme::BODY);
        }
        if let (true, Some(px)) = (self.settings.scale_bar && area.width() >= 100.0, series.pixel_um()) {
            let shown = area.width().min(size.x * place.scale) / place.scale;
            let um = crate::export::bar_length(px * shown as f64);
            let last = tiles.last().unwrap().area;
            let seen = Rect::from_min_max(place.screen(last, Vec2::ZERO), place.screen(last, size)).intersect(last);
            scale_bar(ui.painter(), seen.max - vec2(14.0, 12.0), um, (um / px) as f32 * place.scale);
        }
        if resp.secondary_clicked()
            && let Some(p) = resp.interact_pointer_pos()
            && let Some(t) = tiles.iter().find(|t| t.area.contains(p)) {
                let at = place.image(t.area, p);
                let l = self.looks.get_mut(s).unwrap();
                l.picked = l.regions.iter().rev().find(|r| r.on && r.roi.contains(at.x, at.y)).map(|r| r.id);
            }
        self.image_menu(&resp);
        self.readout(s, &resp, &tiles, place, (w, h));
    }

    fn image_menu(&mut self, resp: &egui::Response) {
        resp.context_menu(|ui| {
            ui.set_min_width(220.0);
            for (i, group) in [&[Action::RemoveRegion, Action::ClearRegions][..], &[Action::Fit, Action::ActualSize, Action::AutoRange, Action::ScaleBar], &[Action::CopyView, Action::SaveView]].into_iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                group.iter().for_each(|a| self.item(ui, *a));
            }
        });
    }

    /// With several curves for a region the colours tell the curves apart, so the regions stay white and go by number.
    pub(super) fn colours_by_curve(&self, s: &SeriesRef) -> bool {
        self.selected.len() > 1 || self.looks[s].channels.iter().filter(|c| c.on).count() > 1
    }

    /// Position and recorded counts under the pointer, for the status bar.
    fn readout(&mut self, s: &SeriesRef, resp: &egui::Response, tiles: &[Tile], place: Place, (w, h): (usize, usize)) {
        let Some((p, t)) = resp.hover_pos().and_then(|p| tiles.iter().find(|t| t.area.contains(p)).map(|t| (p, t))) else { return };
        let at = place.image(t.area, p);
        if at.x < 0.0 || at.y < 0.0 || at.x >= w as f32 || at.y >= h as f32 {
            return;
        }
        let (x, y) = (at.x as usize, at.y as usize);
        let series = s.get();
        let mut text = format!("X {x}  Y {y} px");
        if let Some(px) = series.pixel_um() {
            text += &format!("  ({}, {} µm)", fmt(x as f64 * px), fmt(y as f64 * px));
        }
        text += "    ";
        if !matches!(self.view, View::Band | View::Unmixed) {
            let look = &self.looks[s];
            for (c, _) in look.channels.iter().enumerate().filter(|(i, c)| t.ch.map_or(c.on, |t| t == *i)) {
                let Some(raw) = series.one(&s.file.map, c, t.k, look.t, (x, y)) else { break };
                let name = if series.channels.len() > 1 { channel_name(series, c) } else { "Intensity".into() };
                if !series.recorded(&s.file.map, c, t.k, look.t, (x, y)) {
                    text += &format!("  {name}: not recorded");
                    continue;
                }
                text += &format!("  {name}: {}", fmt(data::stats(&raw, series.pixel(c), (1, 1), None).0));
            }
        }
        self.probe = Some(text);
    }

    fn pointer(&mut self, ui: &Ui, s: &SeriesRef, resp: &egui::Response, tiles: &[Tile], place: &mut Place, size: (usize, usize)) {
        let under = |p: Pos2| tiles.iter().position(|t| t.area.contains(p));
        let grip = 7.0;
        let corner = |look: &Look, area: Rect, p: Pos2| {
            let r = look.regions.iter().find(|r| Some(r.id) == look.picked && r.on)?;
            let (a, b) = (vec2(r.roi.x0 as f32, r.roi.y0 as f32), vec2(r.roi.x1 as f32, r.roi.y1 as f32));
            let all = [(a, b), (b, a), (vec2(a.x, b.y), vec2(b.x, a.y)), (vec2(b.x, a.y), vec2(a.x, b.y))];
            all.into_iter().find(|(c, _)| place.screen(area, *c).distance(p) < grip).map(|(_, fixed)| (r.id, fixed.to_pos2(), r.roi.shape))
        };
        let inside = |look: &Look, at: Pos2| look.regions.iter().rev().find(|r| r.on && r.roi.contains(at.x, at.y)).map(|r| (r.id, r.roi));
        let look = self.looks.get_mut(s).unwrap();
        if let Some((p, i)) = resp.hover_pos().and_then(|p| Some((p, under(p)?))) {
            let hand = self.settings.tool == Tool::Hand || ui.input(|i| i.key_down(Key::Space));
            let icon = if hand {
                egui::CursorIcon::Grab
            } else if corner(look, tiles[i].area, p).is_some() {
                egui::CursorIcon::Crosshair
            } else if inside(look, place.image(tiles[i].area, p)).is_some() {
                egui::CursorIcon::Move
            } else {
                egui::CursorIcon::Crosshair
            };
            ui.ctx().set_cursor_icon(icon);
        }
        if resp.drag_started()
            && let Some((p, i)) = ui.input(|i| i.pointer.press_origin()).and_then(|p| Some((p, under(p)?))) {
                let (space, shift) = ui.input(|i| (i.key_down(Key::Space), i.modifiers.shift));
                let at = place.image(tiles[i].area, p);
                let shape = if self.settings.tool == Tool::Ellipse { Shape::Ellipse } else { Shape::Rect };
                let d = if resp.drag_started_by(PointerButton::Middle) || space || self.settings.tool == Tool::Hand {
                    Drag::Pan
                } else if resp.drag_started_by(PointerButton::Secondary) {
                    return;
                } else if shift {
                    Drag::New { shape, from: at, backdrop: true }
                } else if let Some((id, fixed, shape)) = corner(look, tiles[i].area, p) {
                    Drag::Corner { id, fixed, shape }
                } else if let Some((id, roi)) = inside(look, at) {
                    look.picked = Some(id);
                    Drag::Move { id, roi, from: at }
                } else {
                    Drag::New { shape, from: at, backdrop: false }
                };
                if let Drag::New { backdrop: false, .. } = d {
                    look.picked = None;
                }
                self.drag = Some((d, i));
            }
        if let (Some((d, i)), Some(p)) = (&mut self.drag, resp.interact_pointer_pos().filter(|_| resp.dragged())) {
            let at = place.image(tiles[(*i).min(tiles.len() - 1)].area, p);
            let set = |look: &mut Look, id: usize, roi: Roi| {
                if let Some(r) = look.regions.iter_mut().find(|r| r.id == id) {
                    r.roi = roi;
                }
            };
            match d {
                Drag::Pan => place.centre -= resp.drag_delta() / place.scale,
                Drag::Move { id, roi, from } => set(look, *id, roi.moved((at.x - from.x).round() as i32, (at.y - from.y).round() as i32, size)),
                Drag::Corner { id, fixed, shape } => {
                    if let Some(r) = Roi::from_drag(*shape, (fixed.x, fixed.y), (at.x, at.y), size) {
                        set(look, *id, r);
                    }
                }
                Drag::New { shape, from, backdrop } => {
                    if let Some(roi) = Roi::from_drag(*shape, (from.x, from.y), (at.x, at.y), size) {
                        if *backdrop {
                            look.backdrop = Some(roi);
                            self.settings.options.background = Background::Region;
                        } else {
                            // from here on it is the corner of a region that exists, measured while it grows
                            let id = (1..).find(|i| look.regions.iter().all(|r| r.id != *i)).unwrap();
                            look.regions.push(Region { id, roi, on: true });
                            look.picked = Some(id);
                            *d = Drag::Corner { id, fixed: *from, shape: *shape };
                        }
                    }
                }
            }
        }
        if resp.drag_stopped() {
            self.drag = None;
        }
        if resp.clicked()
            && let Some((p, i)) = resp.interact_pointer_pos().and_then(|p| Some((p, under(p)?))) {
                let at = place.image(tiles[i].area, p);
                look.picked = inside(look, at).map(|r| r.0);
                if self.settings.layout.tab == Tab::Unmixing && at.x >= 0.0 && at.y >= 0.0 {
                    self.mixer.pixel = Some(((at.x as usize).min(size.0 - 1), (at.y as usize).min(size.1 - 1)));
                }
                if let Some(b) = self.beads.get_mut(s) {
                    b.picked = if look.picked.is_none() { b.under(tiles[i].k, at) } else { None };
                }
                if self.view == View::All && tiles[i].ch.is_none() {
                    look.k = tiles[i].k;
                    look.chosen = true;
                }
            }
        if resp.double_clicked() {
            match (self.view, resp.interact_pointer_pos().and_then(under)) {
                (View::All, Some(i)) => {
                    if let Some(c) = tiles[i].ch {
                        look.channels.iter_mut().enumerate().for_each(|(j, x)| x.on = j == c);
                    }
                    self.view = View::Plane;
                }
                _ => {
                    self.zoom = 1.0;
                    place.centre = vec2(size.0 as f32, size.1 as f32) / 2.0;
                }
            }
        }
    }

    fn paint_regions(&self, p: &egui::Painter, look: &Look, several: bool, area: Rect, place: Place, small: bool) {
        let rect = |r: &Roi| Rect::from_min_max(place.screen(area, vec2(r.x0 as f32, r.y0 as f32)), place.screen(area, vec2(r.x1 as f32, r.y1 as f32)));
        let outline = |r: &Roi, s: Stroke, dash: bool| {
            let q = rect(r);
            let pts: Vec<Pos2> = match r.shape {
                Shape::Rect => vec![q.left_top(), q.right_top(), q.right_bottom(), q.left_bottom(), q.left_top()],
                Shape::Ellipse => (0..=64).map(|i| (i as f32 / 64.0 * std::f32::consts::TAU).sin_cos()).map(|(a, b)| q.center() + vec2(b * q.width(), a * q.height()) / 2.0).collect(),
            };
            p.line(pts.clone(), Stroke::new(s.width + 2.0, Color32::from_black_alpha(130)));
            if dash {
                theme::dashed(p, &pts, s)
            } else {
                p.line(pts, s);
            }
        };
        if let (Some(b), Background::Region) = (&look.backdrop, self.settings.options.background) {
            outline(b, Stroke::new(1.5_f32, theme::BACKDROP), true);
            if !small {
                theme::on_image(p, rect(b).left_top() + vec2(5.0, -3.0), Align2::LEFT_BOTTOM, "Background", 12.0);
            }
        }
        for r in look.regions.iter().filter(|r| r.on) {
            let c = if several { Color32::WHITE } else { theme::rgb(look.color(r.id)) };
            let picked = look.picked == Some(r.id);
            outline(&r.roi, Stroke::new(if picked && !small { 2.0_f32 } else { 1.5 }, c), false);
            if small {
                continue;
            }
            let q = rect(&r.roi);
            theme::on_image(p, q.left_top() + vec2(5.0, -3.0), Align2::LEFT_BOTTOM, &r.id.to_string(), 12.0);
            if picked {
                for c in [q.left_top(), q.right_top(), q.left_bottom(), q.right_bottom()] {
                    p.rect(Rect::from_center_size(c, vec2(7.0, 7.0)), 1.0, Color32::WHITE, Stroke::new(1.0_f32, Color32::BLACK), StrokeKind::Middle);
                }
            }
        }
    }

    pub(super) fn volume_stage(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let stage = ui.available_rect_before_wrap();
        self.stage = stage;
        let resp = ui.interact(stage, ui.id().with("volume"), Sense::click_and_drag());
        let ready = self.volume.as_ref().is_some_and(|v| v.0.series == *s);
        if !ready {
            ui.put(Rect::from_center_size(stage.center(), vec2(28.0, 28.0)), egui::Spinner::new());
            return;
        }
        let radius = self.volume.as_ref().unwrap().1.radius();
        let before = self.camera;
        if resp.dragged() {
            let d = resp.drag_delta();
            if resp.dragged_by(PointerButton::Primary) && !ui.input(|i| i.modifiers.shift) {
                self.camera.yaw -= d.x * 0.4;
                self.camera.pitch = (self.camera.pitch + d.y * 0.4).clamp(-90.0, 90.0);
            } else {
                let k = self.camera.scale([stage.width(), stage.height()], radius);
                self.camera.pan[0] -= d.x / k;
                self.camera.pan[1] -= d.y / k;
            }
        }
        if resp.hovered() {
            let k = ui.input(|i| i.zoom_delta() * (i.smooth_scroll_delta.y / 240.0).exp());
            self.camera.zoom = (self.camera.zoom * k).clamp(0.3, 30.0);
        }
        if resp.double_clicked() {
            self.fit();
        }
        if self.spin {
            self.camera.yaw += ui.input(|i| i.stable_dt).min(0.1) * 24.0;
            ui.ctx().request_repaint();
        }
        self.camera.fov = self.settings.volume.fov;
        if self.camera != before {
            self.moved = Some(Instant::now());
        }
        // coarser while it moves, sharp as soon as it rests
        let still = self.moved.is_none_or(|m| m.elapsed().as_millis() > 140);
        if !still {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
        }
        let ppp = ui.ctx().pixels_per_point();
        let px = stage.size() * ppp;
        let f = if still { 1.0 } else { (700_000.0 / (px.x * px.y)).sqrt().min(1.0) };
        let size = [(px.x * f) as i32, (px.y * f) as i32].map(|v| v.max(1));

        let v = self.settings.volume;
        let look = self.looks[s].clone();
        let series = s.get().clone();
        let one = series.channels.len() == 1;
        let channels = look
            .channels
            .iter()
            .enumerate()
            .take(4)
            .map(|(i, c)| {
                // 8-bit counts are stored as they are, wider ones as a fraction of full scale
                let full = if self.volume.as_ref().unwrap().1.nch > 0 && series.pixel(i) == crate::lif::Pixel::U8 { 255.0 } else { series.full_scale(i) as f32 };
                (c.on, c.lo / full, c.hi / full, lut::colour(c.lut, 550.0))
            })
            .collect();
        let cam = Camera { ..self.camera };
        let lut = self.gpu.lut(if one { look.channels[0].lut } else { 0 }, 550.0);
        let cmap = self.gpu.lut(v.map, 550.0);
        let vol = &self.volume.as_ref().unwrap().1;
        let look = VolumeLook { camera: cam, mode: v.mode, depth: v.depth, density: v.density, threshold: v.threshold, clip: self.clip, channels, lut, cmap };
        let longest = *vol.dims.iter().max().unwrap() as f32;
        let steps = if still { (longest * 1.4).clamp(128.0, 640.0) } else { (longest * 0.7).clamp(96.0, 256.0) } as i32;
        let tex = self.gpu.render_volume(vol, &look, size, steps);
        let quad = Quad { tex, lut, layer: 0, dst: [0.0, 0.0, 1.0, 1.0], src: [0.0, 0.0, 1.0, 1.0], range: (0.0, 1.0), rgb: true, add: false };
        ui.painter().add(egui::PaintCallback { rect: stage, callback: Arc::new(CallbackFn::new(self.gpu.painter(vec![quad]))) });
        if v.frame {
            self.paint_box(ui.painter(), stage, vol.half(), radius, &data::sides(&series, vol.half().map(|v| v as f64 * 2.0)));
        }
        if v.axes {
            self.paint_axes(ui.painter(), stage);
        }
        if v.depth {
            depth_bar(ui.painter(), stage, v.map, data::depth(&series));
        }
        if let Some(why) = data::unscaled(&series) {
            theme::on_image(ui.painter(), stage.left_top() + vec2(12.0, 10.0), Align2::LEFT_TOP, why, theme::BODY);
        }
        self.image_menu(&resp);
        if series.pixel_um().is_some() && self.settings.scale_bar {
            let k = self.camera.scale([stage.width(), stage.height()], radius);
            let um = crate::export::bar_length((stage.width() / k) as f64 * 0.7);
            scale_bar(ui.painter(), stage.max - vec2(16.0, 14.0), um, um as f32 * k);
        }
    }

    /// Which way the axes of the stack point.
    fn paint_axes(&self, p: &egui::Painter, stage: Rect) {
        let c = stage.left_bottom() + vec2(44.0, -44.0);
        let rows = self.camera.rows();
        let mut axes: Vec<usize> = vec![0, 1, 2];
        axes.sort_by(|a, b| rows[*b][2].total_cmp(&rows[*a][2])); // the far ones first
        for a in axes {
            let d = vec2(rows[a][0], rows[a][1]);
            let color = theme::rgb([[240, 110, 110], [120, 210, 130], [110, 165, 255]][a]);
            p.line_segment([c, c + d * 24.0], Stroke::new(2.0_f32, color));
            p.text(c + d * 33.0, Align2::CENTER_CENTER, ["X", "Y", "Z"][a], theme::strong(theme::SMALL), color);
        }
    }

    fn paint_box(&self, p: &egui::Painter, stage: Rect, e: [f32; 3], radius: f32, names: &[String; 3]) {
        let size = [stage.width(), stage.height()];
        let at = |i: usize| self.camera.project(std::array::from_fn(|a| if i >> a & 1 == 1 { e[a] } else { -e[a] }), size, radius);
        let far = (0..8).max_by(|a, b| at(*a)[2].total_cmp(&at(*b)[2])).unwrap();
        for i in 0..8 {
            for a in 0..3 {
                if i >> a & 1 == 0 {
                    let j = i | 1 << a;
                    let (u, v) = (at(i), at(j));
                    let c = Color32::from_gray(if i == far || j == far { 70 } else { 150 });
                    p.line_segment([stage.center() + vec2(u[0], u[1]), stage.center() + vec2(v[0], v[1])], Stroke::new(1.0_f32, c));
                }
            }
        }
        // the length of each side, on the outermost edge along it
        for (a, text) in names.iter().enumerate() {
            let edge = (0..8).filter(|i| i >> a & 1 == 0).map(|i| (at(i), at(i | 1 << a))).max_by(|p, q| {
                let out = |s: &([f32; 3], [f32; 3])| (s.0[0] + s.1[0]).abs() * 0.3 + (s.0[1] + s.1[1]);
                out(p).total_cmp(&out(q))
            });
            let Some((u, v)) = edge else { continue };
            if (u[0] - v[0]).hypot(u[1] - v[1]) < 50.0 {
                continue;
            }
            let mid = vec2(u[0] + v[0], u[1] + v[1]) / 2.0;
            // clear of the edge, however wide the text and whichever way the edge runs
            let half = theme::size_of(p, text, egui::FontId::proportional(theme::SMALL)) / 2.0 + vec2(8.0, 6.0);
            let run = vec2(v[0] - u[0], v[1] - u[1]).normalized();
            let side = vec2(run.y, -run.x);
            let side = if side.dot(mid) < 0.0 { -side } else { side };
            let away = side * (side.x.abs() * half.x + side.y.abs() * half.y);
            p.text(stage.center() + mid + away, Align2::CENTER_CENTER, text, egui::FontId::proportional(theme::SMALL), theme::MUTED);
        }
    }
}

fn scale_bar(p: &egui::Painter, corner: Pos2, um: f64, len: f32) {
    let bar = Rect::from_min_max(corner - vec2(len, 4.0), corner);
    p.rect_filled(bar.expand(1.0), 0.0, Color32::from_black_alpha(140));
    p.rect_filled(bar, 0.0, Color32::WHITE);
    theme::on_image(p, bar.center_top() - vec2(0.0, 4.0), Align2::CENTER_BOTTOM, &crate::export::um_text(um), 13.0);
}

fn depth_bar(p: &egui::Painter, stage: Rect, map: usize, (deep, unit): (f64, &str)) {
    let r = Rect::from_min_size(pos2(stage.right() - 30.0, stage.top() + 24.0), vec2(12.0, 160.0f32.min(stage.height() * 0.4)));
    let t = lut::table(map, 550.0);
    let n = 40;
    for i in 0..n {
        let y = r.top() + r.height() * i as f32 / n as f32;
        p.rect_filled(Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), r.height() / n as f32 + 0.5)), 0.0, theme::rgb(t[i * 255 / (n - 1)]));
    }
    for (y, v) in [(r.top(), 0.0), (r.center().y, deep / 2.0), (r.bottom(), deep)] {
        p.text(pos2(r.left() - 6.0, y), Align2::RIGHT_CENTER, format!("{} {unit}", fmt(v)), egui::FontId::proportional(12.0), theme::TEXT);
    }
}
