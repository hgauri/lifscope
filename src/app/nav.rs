//! Above the image: what it is and how it is viewed. Below it: where in the series it lies.
use super::action::Action;
use super::*;
use crate::theme::Icon;
use eframe::egui::{Align, DragValue, Layout as Flow, RichText, Slider, Ui, vec2};

impl App {
    pub(super) fn viewer_head(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let series = s.get().clone();
        egui::TopBottomPanel::top("viewer head").exact_height(30.0).frame(theme::bar(theme::HEADER)).show_inside(ui, |ui| {
            ui.with_layout(Flow::right_to_left(Align::Center), |ui| {
                let kind = series.kind();
                let one = match kind {
                    Kind::Lambda => "Band",
                    Kind::Time => "Frame",
                    Kind::Stack => "Slice",
                    Kind::Image => "Overlay",
                };
                let tip = |t: &str, k: u8| format!("{t} ({k})");
                let mut options = vec![
                    (View::Plane, Icon::Image, one, tip("One image in full resolution", 1), true),
                    (View::All, Icon::Gallery, if kind == Kind::Image { "Channels" } else { "Gallery" }, tip("Every image side by side", 2), self.view_fits(View::All, kind, &series)),
                ];
                if kind != Kind::Image {
                    options.push((View::Band, Icon::Blend, "Projection", tip("A range of images combined into one", 3), series.planes() > 1));
                }
                if kind == Kind::Stack {
                    options.push((View::Volume, Icon::Cuboid, "3D", tip("The stack as a volume", 4), true));
                }
                if self.mixer.outcome.is_some() && self.view_fits(View::Unmixed, kind, &series) {
                    options.push((View::Unmixed, Icon::Unmix, "Unmixed", "The amounts of the references".into(), true));
                }
                let mut view = self.view;
                theme::segments(ui, &mut view, &options);
                if view != self.view {
                    self.run(Action::Show(view), &ui.ctx().clone());
                }
                ui.with_layout(Flow::left_to_right(Align::Center), |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(20.0, 16.0), egui::Sense::hover());
                    super::files::badge(ui.painter(), &series, r.center());
                    ui.add(egui::Label::new(RichText::new(&series.name).font(theme::strong(theme::BODY))).truncate());
                    let mut what = vec![s.file.file_name()];
                    what.extend(series.ex.as_ref().map(|e| format!("excitation {e} nm")));
                    what.extend(series.em.as_ref().filter(|_| series.channels.len() == 1).map(|e| format!("detection {e} nm")));
                    ui.add(egui::Label::new(RichText::new(what.join(", ")).small().color(theme::MUTED)).truncate());
                });
            });
        });
    }

    pub(super) fn navigation(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let series = s.get().clone();
        let (n, times) = (series.planes(), series.times());
        let volume = self.view == View::Volume;
        let rows = usize::from(n > 1 && !volume && self.view != View::Unmixed) + usize::from(times > 1);
        if rows == 0 {
            return;
        }
        egui::TopBottomPanel::bottom("navigation").exact_height(4.0 + 28.0 * rows as f32).frame(theme::bar(theme::HEADER)).show_inside(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
            ui.add_space(2.0);
            if n > 1 && !volume && self.view != View::Unmixed {
                if self.view == View::Band { self.range_row(ui, s) } else { self.plane_row(ui, s, n) }
            }
            if times > 1 {
                let mut t = self.looks[s].t;
                let place = if series.kind() == Kind::Time { String::new() } else { "time point".into() };
                self.steps(ui, "T", &mut t, times, true, place);
                self.look(s).t = t;
            }
        });
    }

    fn plane_row(&mut self, ui: &mut Ui, s: &SeriesRef, n: usize) {
        let series = s.get();
        let name = match series.kind() {
            Kind::Lambda => "λ",
            Kind::Time => "T",
            _ => "Z",
        };
        let mut k = self.looks[s].k;
        let place = Self::plane_name(series, &series.axis_values(), k);
        let before = k;
        self.steps(ui, name, &mut k, n, false, place);
        if k != before {
            let l = self.look(s);
            (l.k, l.chosen) = (k, true);
        }
    }

    /// Step, play, slide or type the number; the position in real units on the right.
    fn steps(&mut self, ui: &mut Ui, name: &str, k: &mut usize, n: usize, time: bool, place: String) {
        // in a narrow window the slider needs the room more; Home and End do the same
        let ends = ui.available_width() > 620.0;
        ui.push_id(name, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(14.0, theme::CONTROL), egui::Sense::hover());
                ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, name, theme::strong(theme::BODY), theme::MUTED);
                ui.spacing_mut().item_spacing.x = 1.0;
                let playing = self.playing.is_some() && self.play_time == time;
                for (icon, tip, to) in [(Icon::SkipBack, "First (Home)", 0), (Icon::ChevronLeft, "Previous (left arrow)", k.saturating_sub(1))].into_iter().skip(usize::from(!ends)) {
                    if theme::icon_button(ui, icon, false, tip).clicked() {
                        *k = to;
                    }
                }
                if theme::icon_button(ui, if playing { Icon::Pause } else { Icon::Play }, playing, if playing { "Pause (P)" } else { "Play (P)" }).clicked() {
                    if self.playing.is_some() && !playing {
                        self.playing = None;
                    }
                    self.toggle_play(time);
                }
                for (icon, tip, to) in [(Icon::ChevronRight, "Next (right arrow)", (*k + 1).min(n - 1)), (Icon::SkipForward, "Last (End)", n - 1)].into_iter().take(1 + usize::from(ends)) {
                    if theme::icon_button(ui, icon, false, tip).clicked() {
                        *k = to;
                    }
                }
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.with_layout(Flow::right_to_left(Align::Center), |ui| {
                    if theme::icon_button(ui, Icon::Repeat, self.settings.repeat, "Repeat when playing").clicked() {
                        self.settings.repeat ^= true;
                    }
                    if ui.max_rect().width() > 330.0 {
                        theme::number(ui, 54.0, DragValue::new(&mut self.settings.fps).range(1.0..=60.0).max_decimals(0).suffix(" fps")).on_hover_text("Playing speed");
                    }
                    let (r, _) = ui.allocate_exact_size(vec2(if ends { 84.0 } else { 64.0 }, theme::CONTROL), egui::Sense::hover());
                    ui.painter().text(r.right_center(), egui::Align2::RIGHT_CENTER, place, theme::strong(theme::BODY), theme::TEXT);
                    let (r, _) = ui.allocate_exact_size(vec2(34.0, theme::CONTROL), egui::Sense::hover());
                    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, format!("/ {n}"), egui::FontId::proportional(theme::BODY), theme::MUTED);
                    let mut one = *k + 1;
                    theme::number(ui, 44.0, DragValue::new(&mut one).range(1..=n)).on_hover_text("Type a number to go there");
                    *k = one - 1;
                    ui.spacing_mut().slider_width = (ui.available_width() - 4.0).max(40.0);
                    ui.add(Slider::new(k, 0..=n - 1).show_value(false));
                });
            });
        });
    }

    /// The first and last image of a projection.
    fn range_row(&mut self, ui: &mut Ui, s: &SeriesRef) {
        let series = s.get().clone();
        let xs = series.axis_values();
        let n = xs.len();
        let look = self.looks.get_mut(s).unwrap();
        let (mut a, mut b) = look.band;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(44.0, theme::CONTROL), egui::Sense::hover());
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, "Range", theme::strong(theme::BODY), theme::MUTED);
            let text = format!("{} to {}, {} images", Self::plane_name(&series, &xs, a), Self::plane_name(&series, &xs, b), b - a + 1);
            ui.with_layout(Flow::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(text).font(theme::strong(theme::BODY)));
                for (v, tip) in [(&mut b, "Last image"), (&mut a, "First image")] {
                    let mut one = *v + 1;
                    theme::number(ui, 44.0, DragValue::new(&mut one).range(1..=n)).on_hover_text(tip);
                    *v = one - 1;
                }
                let w = ui.available_width();
                theme::span(ui, w, &mut a, &mut b, n);
            });
        });
        look.band = (a.min(b), b.max(a));
    }
}
