//! The design system: colours, type, spacing, icons and the controls built from them. DESIGN.md explains the rules.
//! Nothing outside this file names a colour, a font size or an icon glyph of the interface itself.
use crate::math::wl_rgb;
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Margin, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, Vec2, pos2, vec2};

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

// Surfaces, from the image outwards
pub const STAGE: Color32 = Color32::BLACK;
pub const FIELD: Color32 = hex(0x191C21);
pub const PANEL: Color32 = hex(0x202329);
pub const HEADER: Color32 = hex(0x252930);
pub const BAR: Color32 = hex(0x292D34);
pub const RAISED: Color32 = hex(0x2F343C);
pub const HOVER: Color32 = hex(0x3A414C);
pub const PRESSED: Color32 = hex(0x474E59);
pub const LINE: Color32 = hex(0x353A43);
pub const EDGE: Color32 = hex(0x474E59);
// Text
pub const TEXT: Color32 = hex(0xE6E9EF);
pub const MUTED: Color32 = hex(0xABB3BF);
pub const DIM: Color32 = hex(0x777F8C);
// Meaning
pub const ACCENT: Color32 = hex(0x4DA3FF);
pub const SELECTED: Color32 = hex(0x24476A);
pub const WARNING: Color32 = hex(0xE9B44C);
pub const ERROR: Color32 = hex(0xE76F6F);
pub const BACKDROP: Color32 = hex(0x9CC9FF);
/// The kinds of series, beside the spectrum of a lambda scan.
pub const STACK: Color32 = hex(0x4FD1B5);
pub const TIME: Color32 = hex(0xF2A65A);
pub const PICTURE: Color32 = hex(0xB7A6F2);

// Type
pub const BODY: f32 = 13.0;
pub const SMALL: f32 = 12.0;
pub const TITLE: f32 = 16.0;
// Sizes, on a 4-point grid
pub const CONTROL: f32 = 26.0;
pub const TOOL: f32 = 28.0;
pub const LABEL: f32 = 80.0;
pub const RADIUS: u8 = 3;

/// Curves and their regions, distinct on dark grey and for colour-blind readers in this order.
pub const SERIES: [[u8; 3]; 8] = [[255, 190, 70], [105, 180, 255], [120, 220, 150], [255, 130, 170], [190, 160, 255], [90, 220, 225], [235, 230, 130], [225, 160, 120]];

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn rgbf(c: [f32; 3]) -> Color32 {
    rgb(c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8))
}

/// A wavelength's colour, lightened enough to read as a line or text on grey.
pub fn wave(nm: f64) -> Color32 {
    let c = wl_rgb(nm);
    let top = c.iter().copied().fold(0.01, f32::max);
    rgbf(c.map(|v| v / top * 0.72 + 0.28))
}

/// Segoe UI where Windows has it, else the font that comes with the program, which also fills in missing characters.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    let windows = std::env::var_os("SystemRoot").map(|r| std::path::PathBuf::from(r).join("Fonts"));
    fonts.font_data.insert("icons".into(), FontData::from_static(include_bytes!("../assets/Lucide.ttf")).into());
    for (name, own, file, family) in [("regular", crate::export::REGULAR, "segoeui.ttf", FontFamily::Proportional), ("strong", crate::export::SEMIBOLD, "seguisb.ttf", FontFamily::Name("strong".into()))] {
        fonts.font_data.insert(name.into(), FontData::from_static(own).into());
        let mut order = vec![name.to_string()];
        if let Some(data) = windows.as_ref().and_then(|w| std::fs::read(w.join(file)).ok()) {
            let key = format!("windows {name}");
            fonts.font_data.insert(key.clone(), FontData::from_owned(data).into());
            order.insert(0, key);
        }
        fonts.families.insert(family, order);
    }
    fonts.families.insert(FontFamily::Monospace, fonts.families[&FontFamily::Proportional].clone());
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["icons".into()]);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut(|s| {
        for (style, size) in [(TextStyle::Body, BODY), (TextStyle::Button, BODY), (TextStyle::Small, SMALL), (TextStyle::Monospace, BODY)] {
            s.text_styles.insert(style, FontId::proportional(size));
        }
        s.text_styles.insert(TextStyle::Heading, strong(BODY));
        s.spacing.item_spacing = vec2(6.0, 4.0);
        s.spacing.button_padding = vec2(8.0, 3.0);
        s.spacing.interact_size = vec2(28.0, CONTROL);
        s.spacing.icon_width = 15.0;
        s.spacing.icon_spacing = 6.0;
        s.spacing.menu_margin = Margin::same(4);
        s.spacing.combo_height = 420.0;
        // a thin bar stays in sight wherever there is more to see
        s.spacing.scroll = egui::style::ScrollStyle { bar_width: 8.0, floating_width: 4.0, dormant_handle_opacity: 0.4, ..egui::style::ScrollStyle::floating() };
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.4;
        s.animation_time = 0.06;
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = HEADER;
        v.window_stroke = Stroke::new(1.0_f32, EDGE);
        v.window_shadow = egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(110) };
        v.popup_shadow = v.window_shadow;
        v.extreme_bg_color = FIELD;
        v.text_edit_bg_color = Some(FIELD);
        v.weak_text_color = Some(MUTED);
        v.hyperlink_color = ACCENT;
        v.warn_fg_color = WARNING;
        v.error_fg_color = ERROR;
        v.selection.bg_fill = SELECTED;
        v.selection.stroke = Stroke::new(1.0_f32, TEXT);
        v.slider_trailing_fill = true;
        v.window_corner_radius = CornerRadius::same(4);
        v.menu_corner_radius = CornerRadius::same(4);
        let w = &mut v.widgets;
        for (state, fill, text, edge) in [
            (&mut w.noninteractive, PANEL, TEXT, LINE),
            (&mut w.inactive, RAISED, TEXT, LINE),
            (&mut w.hovered, HOVER, Color32::WHITE, EDGE),
            (&mut w.active, PRESSED, Color32::WHITE, ACCENT),
            (&mut w.open, HOVER, Color32::WHITE, EDGE),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.fg_stroke = Stroke::new(1.0_f32, text);
            state.bg_stroke = Stroke::new(1.0_f32, edge);
            state.corner_radius = CornerRadius::same(RADIUS);
            state.expansion = 0.0;
        }
    });
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(text).font(strong(BODY)));
}

pub fn hint(ui: &mut Ui, text: impl Into<String>) {
    ui.label(egui::RichText::new(text).small().color(MUTED));
}

/// A docked panel's surface; the line towards its neighbour is the panel's own separator.
pub fn dock() -> egui::Frame {
    egui::Frame::new().fill(PANEL)
}

pub fn bar(fill: Color32) -> egui::Frame {
    egui::Frame::new().fill(fill).inner_margin(Margin::symmetric(8, 0))
}

/// The head of a dock: its name, and its own actions on the right.
pub fn dock_title(ui: &mut Ui, title: &str, actions: impl FnOnce(&mut Ui)) {
    bar(HEADER).show(ui, |ui| {
        ui.set_height(TOOL);
        ui.horizontal_centered(|ui| {
            ui.label(egui::RichText::new(title).font(strong(BODY)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.set_width(ui.available_width());
                actions(ui);
            });
        });
    });
}

/// A group of settings that folds away; it stays as it was left.
pub fn section(ui: &mut Ui, title: &str, open: bool, body: impl FnOnce(&mut Ui)) {
    section_with(ui, title, "", open, body);
}

/// The same with a note in the heading on what is switched on inside, for when it is folded.
pub fn section_with(ui: &mut Ui, title: &str, note: &str, open: bool, body: impl FnOnce(&mut Ui)) {
    let id = ui.make_persistent_id(("section", title));
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), CONTROL), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::CollapsingHeader, true, title));
    if resp.clicked() {
        state.toggle(ui);
    }
    let p = ui.painter();
    p.rect_filled(r, 0.0, if resp.hovered() { HOVER } else { HEADER });
    p.hline(r.x_range(), r.top(), Stroke::new(1.0_f32, LINE));
    if resp.has_focus() {
        p.rect_stroke(r.shrink(1.0), 0.0, Stroke::new(1.0_f32, ACCENT), StrokeKind::Inside);
    }
    paint_icon(p, if state.is_open() { Icon::ChevronDown } else { Icon::ChevronRight }, pos2(r.left() + 14.0, r.center().y), 14.0, MUTED);
    p.text(pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, title, strong(BODY), TEXT);
    p.text(r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, note, FontId::proportional(SMALL), MUTED);
    state.show_body_unindented(ui, |ui| {
        egui::Frame::new().inner_margin(Margin { left: 12, right: 12, top: 4, bottom: 8 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
    });
    state.store(ui.ctx());
}

/// A labelled row with the control in a fixed column, so the controls line up.
pub fn row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(LABEL, CONTROL), Sense::hover());
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, FontId::proportional(BODY), MUTED);
        add(ui)
    })
    .inner
}

/// A number to drag or type, on the same dark ground as every other input.
pub fn number(ui: &mut Ui, width: f32, value: egui::DragValue) -> Response {
    // not in a scope of its own, which would keep a row from wrapping
    let before = ui.visuals().widgets.clone();
    let v = &mut ui.visuals_mut().widgets;
    (v.inactive.weak_bg_fill, v.hovered.weak_bg_fill) = (FIELD, FIELD);
    let r = ui.add_sized(vec2(width, CONTROL), value);
    ui.visuals_mut().widgets = before;
    r
}

/// A short text to type.
pub fn number_text(ui: &mut Ui, width: f32, text: &mut String, hint: &str) -> Response {
    ui.add_sized([width, CONTROL], egui::TextEdit::singleline(text).hint_text(hint))
}

/// A drop-down over a list of values.
pub fn pick<T: PartialEq + Copy>(ui: &mut Ui, id: &str, value: &mut T, options: &[(T, &str)]) -> bool {
    let now = options.iter().find(|o| o.0 == *value).map_or("", |o| o.1);
    let before = *value;
    let r = egui::ComboBox::from_id_salt(id)
        .width(ui.available_width() - 2.0)
        .truncate()
        .icon(|ui, r, _, _| paint_icon(ui.painter(), Icon::ChevronDown, r.center(), 14.0, MUTED))
        .selected_text(now)
        .show_ui(ui, |ui| {
            for (v, name) in options {
                ui.selectable_value(value, *v, *name);
            }
        });
    r.response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, now));
    *value != before
}

/// The mark of a kind of series, 18 by 16: a spectrum, stacked sheets, a clock or a picture.
/// Shape and colour both tell them apart. `bands` are the first and last wavelength in nm.
pub fn paint_kind(p: &egui::Painter, kind: crate::lif::Kind, bands: Option<(f64, f64)>, centre: Pos2) {
    use crate::lif::Kind;
    let at = |x: f32, y: f32| centre + vec2(x, y);
    match kind {
        Kind::Lambda => {
            let (a, b) = bands.unwrap_or((420.0, 680.0));
            for (i, h) in [4.0, 8.0, 13.0, 15.0, 11.0, 6.0].into_iter().enumerate() {
                let c = rgbf(crate::math::wl_rgb(a + (b - a) * i as f64 / 5.0));
                p.rect_filled(Rect::from_min_max(at(3.0 * i as f32 - 9.0, 7.5 - h), at(3.0 * i as f32 - 6.5, 7.5)), 0.0, c);
            }
        }
        Kind::Stack => {
            // from the bottom up, each sheet hiding a part of the one below
            for (y, share) in [(3.5, 0.35), (0.0, 0.6), (-3.5, 1.0)] {
                let sheet = vec![at(-8.5, y), at(0.0, y - 4.0), at(8.5, y), at(0.0, y + 4.0)];
                p.add(egui::Shape::convex_polygon(sheet, PANEL.lerp_to_gamma(STACK, share), Stroke::new(1.0_f32, PANEL)));
            }
        }
        Kind::Time => {
            p.circle(centre, 7.0, TIME.gamma_multiply(0.18), Stroke::new(1.5_f32, TIME));
            p.line(vec![at(0.0, -4.5), centre, at(3.2, 1.8)], Stroke::new(1.5_f32, TIME));
        }
        Kind::Image => {
            let r = Rect::from_center_size(centre, vec2(17.0, 14.0));
            p.rect(r, 2.0, PICTURE.gamma_multiply(0.18), Stroke::new(1.3_f32, PICTURE), StrokeKind::Inside);
            p.circle_filled(at(-3.5, -2.5), 1.6, PICTURE);
            p.add(egui::Shape::convex_polygon(vec![at(-4.5, 5.0), at(1.8, -2.0), at(7.0, 5.0)], PICTURE, Stroke::NONE));
        }
    }
}

/// Joined buttons for a choice that should stay in sight.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, Icon, &str, String, bool)]) {
    let font = FontId::proportional(BODY);
    let widths: Vec<f32> = options.iter().map(|o| size_of(ui.painter(), o.2, font.clone()).x.ceil() + 42.0).collect();
    let (area, _) = ui.allocate_exact_size(vec2(widths.iter().sum(), CONTROL), Sense::hover());
    ui.painter().rect(area, RADIUS as f32, FIELD, Stroke::new(1.0_f32, LINE), StrokeKind::Inside);
    let mut x = area.left();
    for (o, w) in options.iter().zip(widths) {
        let r = Rect::from_min_size(pos2(x, area.top()), vec2(w, area.height()));
        x += w;
        let on = *value == o.0;
        let resp = ui.interact(r, ui.id().with(o.2), if o.4 { Sense::click() } else { Sense::hover() }).on_hover_text(&o.3);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, o.4, on, o.2));
        let p = ui.painter();
        if on || (o.4 && resp.hovered()) {
            p.rect_filled(r.shrink(1.0), RADIUS as f32 - 1.0, if on { SELECTED } else { HOVER });
        }
        if resp.has_focus() {
            p.rect_stroke(r.shrink(1.0), RADIUS as f32, Stroke::new(1.0_f32, ACCENT), StrokeKind::Inside);
        }
        let c = if !o.4 { DIM } else if on || resp.hovered() { Color32::WHITE } else { MUTED };
        paint_icon(p, o.1, pos2(r.left() + 17.0, r.center().y), 15.0, c);
        p.text(pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, o.2, font.clone(), c);
        if resp.clicked() {
            *value = o.0;
        }
    }
}

/// A choice between a few words, for what a panel shows.
pub fn words<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) {
    ui.spacing_mut().item_spacing.x = 2.0;
    for (v, name) in options {
        if ui.add(egui::Button::new(*name).selected(*value == *v).frame(true).fill(if *value == *v { SELECTED } else { Color32::TRANSPARENT }).min_size(vec2(0.0, CONTROL))).clicked() {
            *value = *v;
        }
    }
    ui.spacing_mut().item_spacing.x = 6.0;
}

/// Tabs of a dock: the open one is underlined and lighter.
pub fn tabs<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, String)]) {
    for (v, name) in options {
        let on = *value == *v;
        let w = size_of(ui.painter(), name, strong(BODY)).x + 20.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, TOOL), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, name));
        let p = ui.painter();
        if on || resp.hovered() {
            p.rect_filled(r, 0.0, if on { PANEL } else { HOVER });
        }
        if on {
            p.rect_filled(Rect::from_min_size(r.min, vec2(w, 2.0)), 0.0, ACCENT);
        }
        if resp.has_focus() {
            p.rect_stroke(r.shrink(1.0), 0.0, Stroke::new(1.0_f32, ACCENT), StrokeKind::Inside);
        }
        p.text(r.center(), Align2::CENTER_CENTER, name, if on { strong(BODY) } else { FontId::proportional(BODY) }, if on { TEXT } else { MUTED });
        if resp.clicked() {
            *value = *v;
        }
    }
}

/// Lucide, subset to what the program uses (assets/Lucide.ttf). Each name stands for one meaning everywhere.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    FolderOpen,
    Folder,
    Save,
    ImageDown,
    Chart,
    Copy,
    Undo,
    Redo,
    Hand,
    Rect,
    Ellipse,
    ZoomIn,
    ZoomOut,
    Fit,
    Play,
    Pause,
    SkipBack,
    SkipForward,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    Repeat,
    Eye,
    EyeOff,
    Close,
    PanelLeft,
    PanelBottom,
    PanelRight,
    TriangleAlert,
    Info,
    Image,
    Gallery,
    Blend,
    Auto,
    Trash,
    Focus,
    Check,
    Reset,
    Expand,
    Scaling,
    Cuboid,
    Unmix,
    Film,
}

impl Icon {
    pub fn glyph(self) -> char {
        match self {
            Icon::FolderOpen => '\u{e247}',
            Icon::Folder => '\u{e0d7}',
            Icon::Save => '\u{e14d}',
            Icon::ImageDown => '\u{e53c}',
            Icon::Chart => '\u{e2a5}',
            Icon::Copy => '\u{e09e}',
            Icon::Undo => '\u{e2a1}',
            Icon::Redo => '\u{e2a0}',
            Icon::Hand => '\u{e1d7}',
            Icon::Rect => '\u{e167}',
            Icon::Ellipse => '\u{e076}',
            Icon::ZoomIn => '\u{e1b6}',
            Icon::ZoomOut => '\u{e1b7}',
            Icon::Fit => '\u{e112}',
            Icon::Play => '\u{e13c}',
            Icon::Pause => '\u{e12e}',
            Icon::SkipBack => '\u{e15f}',
            Icon::SkipForward => '\u{e160}',
            Icon::ChevronLeft => '\u{e06e}',
            Icon::ChevronRight => '\u{e06f}',
            Icon::ChevronDown => '\u{e06d}',
            Icon::Repeat => '\u{e146}',
            Icon::Eye => '\u{e0ba}',
            Icon::EyeOff => '\u{e0bb}',
            Icon::Close => '\u{e1b2}',
            Icon::PanelLeft => '\u{e12a}',
            Icon::PanelBottom => '\u{e42c}',
            Icon::PanelRight => '\u{e431}',
            Icon::TriangleAlert => '\u{e193}',
            Icon::Info => '\u{e0f9}',
            Icon::Image => '\u{e0f6}',
            Icon::Gallery => '\u{e0ff}',
            Icon::Blend => '\u{e59c}',
            Icon::Auto => '\u{e09d}',
            Icon::Trash => '\u{e18e}',
            Icon::Check => '\u{e06c}',
            Icon::Focus => '\u{e29e}',
            Icon::Reset => '\u{e148}',
            Icon::Expand => '\u{e21a}',
            Icon::Scaling => '\u{e2ec}',
            Icon::Unmix => '\u{e440}',
            Icon::Film => '\u{e0d0}',
            Icon::Cuboid => '\u{e524}',
        }
    }
}

pub fn paint_icon(p: &egui::Painter, icon: Icon, c: Pos2, size: f32, color: Color32) {
    p.text(c, Align2::CENTER_CENTER, icon.glyph(), icon_font(size), color);
}

/// A square button with an icon. The tip names the action and its shortcut.
pub fn icon_button(ui: &mut Ui, icon: Icon, on: bool, tip: &str) -> Response {
    let ok = ui.is_enabled();
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(CONTROL), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, ok, on, tip));
    let p = ui.painter();
    let down = resp.is_pointer_button_down_on();
    if on || resp.hovered() {
        p.rect_filled(r, RADIUS as f32, if on { SELECTED } else if down { PRESSED } else { HOVER });
    }
    if resp.has_focus() {
        p.rect_stroke(r, RADIUS as f32, Stroke::new(1.0_f32, ACCENT), StrokeKind::Inside);
    }
    paint_icon(p, icon, r.center(), 16.0, if !ok { DIM } else if on || resp.hovered() { Color32::WHITE } else { MUTED });
    resp.on_hover_text(tip)
}

/// One line of a menu. The mark before the name shows what is switched on; every name starts at the same place.
pub fn menu_item(ui: &mut Ui, on: bool, label: &str, keys: &str) -> bool {
    let mark = egui::RichText::new(Icon::Check.glyph()).font(icon_font(14.0)).color(if on { ACCENT } else { Color32::TRANSPARENT });
    let r = ui.add(egui::Button::new((mark, label)).shortcut_text(keys));
    let ok = ui.is_enabled();
    r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, ok, on, label));
    if r.clicked() {
        ui.close();
    }
    r.clicked()
}

pub fn menu_switch(ui: &mut Ui, on: &mut bool, label: &str) {
    if menu_item(ui, *on, label, "") {
        *on ^= true;
    }
}

pub fn gap(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, CONTROL), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range().shrink(4.0), Stroke::new(1.0_f32, EDGE));
}

/// How often each count occurs, with the range that is shown as two handles. The counts are on a log scale.
#[allow(clippy::too_many_arguments)]
pub fn histogram(ui: &mut Ui, id: egui::Id, hist: Option<&crate::data::Hist>, axis: f32, full: f32, lo: &mut f32, hi: &mut f32, ramp: &[[u8; 3]; 256]) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::click_and_drag());
    let plot = Rect::from_min_max(r.min + vec2(5.0, 0.0), pos2(r.right() - 5.0, r.bottom() - 14.0));
    let track = Rect::from_min_max(pos2(plot.left(), plot.bottom()), pos2(plot.right(), plot.bottom() + 6.0));
    let to_x = |v: f32| plot.left() + (v / axis).clamp(0.0, 1.0) * plot.width();
    let from_x = |x: f32| ((x - plot.left()) / plot.width()).clamp(0.0, 1.0) * axis;
    let least = full / 4096.0;
    let mut changed = false;
    if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.drag_started() || resp.clicked()) {
        // 0 and 1: a handle; 2: everything between them, which changes the brightness and keeps the contrast
        let press = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
        let which = if resp.drag_started() || resp.clicked() {
            let (a, b) = ((press.x - to_x(*lo)).abs(), (press.x - to_x(*hi)).abs());
            let w = if a.min(b) > 7.0 && press.x > to_x(*lo) && press.x < to_x(*hi) && !resp.clicked() { 2u8 } else { u8::from(b <= a) };
            ui.data_mut(|d| d.insert_temp(id, w));
            w
        } else {
            ui.data(|d| d.get_temp(id)).unwrap_or(1)
        };
        let v = from_x(p.x);
        match which {
            0 => *lo = v.min(*hi - least).max(0.0),
            1 => *hi = v.max(*lo + least),
            _ => {
                let d = (resp.drag_delta().x / plot.width() * axis).clamp(-*lo, (full - *hi).max(0.0));
                (*lo, *hi) = (*lo + d, *hi + d);
            }
        }
        changed = true;
    }
    let p = ui.painter();
    p.rect(plot, 0.0, FIELD, Stroke::new(1.0_f32, LINE), StrokeKind::Outside);
    if let Some(h) = hist {
        let n = plot.width() as usize;
        let per = h.bins.len() as f32 / full.max(1e-9);
        let column = |i: usize| {
            let (a, b) = (axis * i as f32 / n as f32 * per, axis * (i + 1) as f32 / n as f32 * per);
            let (a, b) = (a as usize, (b as usize).max(a as usize + 1));
            h.bins[a.min(h.bins.len() - 1)..b.min(h.bins.len()).max(a.min(h.bins.len() - 1) + 1)].iter().copied().max().unwrap_or(0) as f32
        };
        let top = (0..n).map(column).fold(1.0, f32::max).ln_1p();
        let mut m = egui::Mesh::default();
        for i in 0..n {
            let y = plot.bottom() - column(i).ln_1p() / top * (plot.height() - 3.0);
            m.add_colored_rect(Rect::from_min_max(pos2(plot.left() + i as f32, y), pos2(plot.left() + i as f32 + 1.0, plot.bottom())), DIM);
        }
        p.add(Shape::mesh(m));
    }
    let (a, b) = (to_x(*lo), to_x(*hi));
    for out in [Rect::from_x_y_ranges(plot.left()..=a, plot.y_range()), Rect::from_x_y_ranges(b..=plot.right(), plot.y_range())] {
        p.rect_filled(out, 0.0, Color32::from_black_alpha(110));
    }
    let mut mesh = egui::Mesh::default();
    let n = 32;
    for i in 0..=n {
        let x = track.left() + track.width() * i as f32 / n as f32;
        let t = ((from_x(x) - *lo) / (*hi - *lo).max(1e-9)).clamp(0.0, 1.0);
        let c = rgb(ramp[(t * 255.0) as usize]);
        mesh.colored_vertex(pos2(x, track.top()), c);
        mesh.colored_vertex(pos2(x, track.bottom()), c);
        if i > 0 {
            let k = i as u32 * 2;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
    p.add(Shape::mesh(mesh));
    for x in [a, b] {
        p.vline(x, plot.y_range(), Stroke::new(1.0_f32, TEXT));
        p.add(Shape::convex_polygon(vec![pos2(x, track.top() + 1.0), pos2(x + 5.0, track.bottom() + 5.0), pos2(x - 5.0, track.bottom() + 5.0)], TEXT, Stroke::new(1.0_f32, PANEL)));
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    resp.on_hover_text(format!("Shown from {} to {}\nDrag a handle, or between them to move both", crate::math::fmt(*lo as f64), crate::math::fmt(*hi as f64)));
    changed
}

/// Two handles over whole steps, for a range of planes.
pub fn span(ui: &mut Ui, width: f32, from: &mut usize, to: &mut usize, n: usize) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(width, CONTROL), Sense::click_and_drag());
    let track = Rect::from_center_size(r.center(), vec2(r.width() - 14.0, 4.0));
    let last = (n - 1).max(1) as f32;
    let to_x = |k: usize| track.left() + k as f32 / last * track.width();
    let mut changed = false;
    if let Some(p) = resp.interact_pointer_pos() {
        let k = (((p.x - track.left()) / track.width()).clamp(0.0, 1.0) * last).round() as usize;
        let id = resp.id.with("which");
        let first = if ui.input(|i| i.pointer.any_pressed()) {
            let f = (p.x - to_x(*from)).abs() < (p.x - to_x(*to)).abs() || (*from == *to && k < *from);
            ui.data_mut(|d| d.insert_temp(id, f));
            f
        } else {
            ui.data(|d| d.get_temp(id)).unwrap_or(false)
        };
        let v = if first { &mut *from } else { &mut *to };
        changed = *v != k;
        *v = k;
        if *from > *to {
            std::mem::swap(from, to);
            ui.data_mut(|d| d.insert_temp(id, !first));
        }
    }
    let p = ui.painter();
    p.rect_filled(track, 2.0, FIELD);
    p.rect_filled(Rect::from_x_y_ranges(to_x(*from)..=to_x(*to), track.y_range()), 0.0, ACCENT);
    for k in [*from, *to] {
        p.rect(Rect::from_center_size(pos2(to_x(k), r.center().y), vec2(8.0, 16.0)), 2.0, TEXT, Stroke::new(1.0_f32, PANEL), StrokeKind::Outside);
    }
    changed
}

/// Text on an image, readable on any background.
pub fn on_image(p: &egui::Painter, at: Pos2, align: Align2, text: &str, size: f32) -> Rect {
    let g = p.layout_no_wrap(text.into(), strong(size), Color32::WHITE);
    let r = align.anchor_size(at, g.size());
    p.rect_filled(r.expand2(vec2(5.0, 1.0)), 3.0, Color32::from_black_alpha(150));
    p.galley(r.min, g, Color32::WHITE);
    r
}

pub fn dashed(p: &egui::Painter, pts: &[Pos2], stroke: Stroke) {
    p.extend(Shape::dashed_line(pts, stroke, 5.0, 4.0));
}

pub fn size_of(p: &egui::Painter, text: &str, font: FontId) -> Vec2 {
    p.layout_no_wrap(text.into(), font, TEXT).size()
}
