//! What the whole program looks like: its colors, letters, icons, and the small
//! parts that every panel uses.

use crate::brand;
use crate::controls::paint_icon;
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Rect, Response, RichText, Shadow, Stroke, TextStyle, Ui, pos2, vec2};
use std::sync::Arc;
use studio_compiler::Icon;

const fn gray(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Around the picture, which is the darkest so that the picture stands out.
pub const DEEP: Color32 = gray(18, 16, 18);
/// Behind the tracks and the nodes.
pub const BACK: Color32 = gray(25, 20, 24);
pub const PANEL: Color32 = brand::LICORICE;
/// Bars, and the headings of panels.
pub const BAR: Color32 = gray(42, 33, 39);
pub const RAISED: Color32 = gray(58, 47, 54);
const HOVERED: Color32 = gray(74, 60, 69);
const PRESSED: Color32 = gray(90, 73, 84);
/// Between panels.
pub const LINE: Color32 = gray(14, 11, 13);
/// Around things that lie on a panel.
pub const EDGE: Color32 = gray(72, 59, 68);
pub const TEXT: Color32 = gray(224, 211, 216);
pub const WEAK: Color32 = gray(160, 144, 152);
pub const STRONG: Color32 = brand::WAX_PAPER;
/// Whatever is chosen, in every panel.
pub const ACCENT: Color32 = brand::STRAWBERRY;
/// Text and icons on the accent.
pub const ON_ACCENT: Color32 = brand::LICORICE;
/// Not pink, so that it stands out from what is chosen.
pub const PLAYHEAD: Color32 = brand::WAX_PAPER;
pub const DRAWING: Color32 = gray(72, 132, 210);
pub const EFFECT: Color32 = gray(150, 104, 200);
pub const GROUP: Color32 = gray(66, 150, 108);
pub const SOUND: Color32 = gray(48, 164, 150);

/// The heavier letters, for names and headings.
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for (name, data) in [("inter", &include_bytes!("../fonts/Inter-Regular.ttf")[..]), ("inter-bold", &include_bytes!("../fonts/Inter-SemiBold.ttf")[..])] {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(data)));
    }
    // The others go on having what Inter lacks.
    let plain = fonts.families.entry(FontFamily::Proportional).or_default();
    let rest = plain.clone();
    plain.insert(0, "inter".into());
    fonts.families.insert(FontFamily::Name("bold".into()), std::iter::once("inter-bold".to_string()).chain(rest).collect());
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(style);
}

fn style(style: &mut egui::Style) {
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(10.5)),
        (TextStyle::Body, FontId::proportional(12.5)),
        (TextStyle::Button, FontId::proportional(12.5)),
        (TextStyle::Heading, bold(14.0)),
        (TextStyle::Monospace, FontId::monospace(12.0)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = vec2(7.0, 5.0);
    s.button_padding = vec2(9.0, 4.0);
    s.interact_size = vec2(34.0, 22.0);
    s.menu_margin = Margin::same(7);
    s.window_margin = Margin::same(14);
    s.slider_rail_height = 4.0;
    s.icon_width = 15.0;
    s.icon_width_inner = 9.0;
    s.combo_width = 90.0;
    s.menu_spacing = 4.0;
    style.animation_time = 0.1;

    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = gray(46, 37, 43);
    v.extreme_bg_color = BACK;
    v.faint_bg_color = BAR;
    v.weak_text_color = Some(WEAK);
    v.warn_fg_color = gray(255, 190, 92);
    v.error_fg_color = gray(255, 112, 100);
    v.hyperlink_color = gray(120, 180, 255);
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0, ON_ACCENT);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_stroke = Stroke::new(1.0, EDGE);
    v.window_shadow = Shadow { offset: [0, 12], blur: 36, spread: 0, color: Color32::from_black_alpha(150) };
    v.popup_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(130) };
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.45 };
    let round = CornerRadius::same(5);
    let w = &mut v.widgets;
    for (look, fill, line, text) in [
        (&mut w.noninteractive, PANEL, gray(62, 51, 58), TEXT),
        (&mut w.inactive, RAISED, Color32::TRANSPARENT, TEXT),
        (&mut w.hovered, HOVERED, Color32::from_white_alpha(22), STRONG),
        (&mut w.active, PRESSED, Color32::from_white_alpha(34), STRONG),
        (&mut w.open, gray(56, 45, 52), Color32::TRANSPARENT, STRONG),
    ] {
        (look.bg_fill, look.weak_bg_fill) = (fill, fill);
        look.bg_stroke = Stroke::new(1.0, line);
        look.fg_stroke = Stroke::new(1.0, text);
        look.corner_radius = round;
        look.expansion = 0.0;
    }
    // Boxes to check, and the handles of sliders.
    w.inactive.bg_fill = gray(88, 72, 82);
}

/// The frame of a bar with buttons.
pub fn bar() -> egui::Frame {
    egui::Frame::NONE.fill(BAR).inner_margin(Margin::symmetric(10, 5))
}

/// The heading of a panel.
pub fn title(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text.to_uppercase()).font(bold(10.0)).color(WEAK).extra_letter_spacing(0.8))
}

/// A thin line between groups of buttons.
pub fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 18.0), egui::Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, EDGE));
}

/// A button with an icon, and maybe a word after it.
pub fn button(ui: &mut Ui, icon: &Icon, text: &str, on: bool) -> Response {
    let room = 21.0;
    let font = TextStyle::Button.resolve(ui.style());
    let galley = (!text.is_empty()).then(|| ui.painter().layout_no_wrap(text.into(), font, Color32::PLACEHOLDER));
    let width = galley.as_ref().map_or(28.0, |g| room + 9.0 + g.size().x + 9.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, text));
    let color = paint_button(ui, rect, &response, false);
    // Something that stays on is less loud than the tool that is used.
    let chosen = ui.ctx().animate_bool_with_time(response.id.with("soft"), on, 0.12);
    ui.painter().rect_filled(rect, 6.0, ACCENT.gamma_multiply(0.17 * chosen));
    let color = color.lerp_to_gamma(ACCENT, chosen);
    let middle = if galley.is_some() { pos2(rect.left() + 17.0, rect.center().y) } else { rect.center() };
    paint_icon(ui.painter(), middle, 0.68, icon, color);
    if let Some(galley) = galley {
        let at = pos2(rect.left() + room + 9.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, color);
    }
    response
}

/// The back of a button, which fades in and out. Returns the color for what is
/// on it.
pub fn paint_button(ui: &Ui, rect: Rect, response: &Response, on: bool) -> Color32 {
    let hover = ui.ctx().animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.09);
    let chosen = ui.ctx().animate_bool_with_time(response.id.with("on"), on, 0.12);
    let back = Color32::TRANSPARENT.lerp_to_gamma(if response.is_pointer_button_down_on() { PRESSED } else { HOVERED }, hover);
    ui.painter().rect_filled(rect, 6.0, back);
    ui.painter().rect_filled(rect, 6.0, Color32::TRANSPARENT.lerp_to_gamma(ACCENT, chosen));
    if response.has_focus() {
        ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0, ACCENT), egui::StrokeKind::Outside);
    }
    let plain = if ui.is_enabled() { TEXT.lerp_to_gamma(STRONG, hover) } else { WEAK.gamma_multiply(0.6) };
    plain.lerp_to_gamma(ON_ACCENT, chosen)
}

/// The back of a row in a list, which is a little lighter while it is chosen or
/// under the pointer.
pub fn paint_row(ui: &Ui, rect: Rect, response: &Response, chosen: bool) {
    if chosen {
        ui.painter().rect_filled(rect, 4.0, RAISED);
    } else if response.hovered() || ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(rect, 4.0, BAR);
    }
}

/// A window that waits for an answer.
pub fn modal(id: egui::Id) -> egui::Modal {
    let shadow = Shadow { offset: [0, 16], blur: 48, spread: 0, color: Color32::from_black_alpha(170) };
    let frame = egui::Frame::NONE.fill(gray(46, 37, 43)).stroke(Stroke::new(1.0, EDGE)).corner_radius(12).inner_margin(20).shadow(shadow);
    egui::Modal::new(id).frame(frame).backdrop_color(Color32::from_black_alpha(130))
}

/// A button for the one thing that a window is for.
pub fn main_button(ui: &mut Ui, text: &str) -> Response {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for (look, fill) in [(&mut w.inactive, ACCENT), (&mut w.hovered, gray(255, 145, 174)), (&mut w.active, gray(255, 172, 194))] {
            look.weak_bg_fill = fill;
            look.fg_stroke.color = ON_ACCENT;
        }
        ui.add(egui::Button::new(RichText::new(text).font(bold(12.5)).color(ON_ACCENT)))
    })
    .inner
}

/// A small word on a colored back.
pub fn chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.into(), bold(11.5), STRONG);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(26.0, 8.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 6.0, color.gamma_multiply(0.28));
    ui.painter().circle_filled(pos2(rect.left() + 11.0, rect.center().y), 3.5, color);
    ui.painter().galley(pos2(rect.left() + 19.0, rect.center().y - galley.size().y / 2.0), galley, STRONG);
    response
}

pub mod icons {
    use studio_compiler::Icon;

    pub const BACK: Icon = Icon { lines: &[&[[15.0, 5.0], [8.0, 12.0], [15.0, 19.0]]], filled: &[] };
    pub const FORWARD: Icon = Icon { lines: &[&[[9.0, 5.0], [16.0, 12.0], [9.0, 19.0]]], filled: &[] };
    pub const EFFECT: Icon = Icon {
        lines: &[&[[12.0, 3.0], [14.0, 10.0], [21.0, 12.0], [14.0, 14.0], [12.0, 21.0], [10.0, 14.0], [3.0, 12.0], [10.0, 10.0], [12.0, 3.0]]],
        filled: &[],
    };
    pub const FOLDER: Icon = Icon {
        lines: &[&[[3.5, 18.5], [3.5, 6.0], [9.5, 6.0], [11.5, 8.5], [20.5, 8.5], [20.5, 18.5], [3.5, 18.5]]],
        filled: &[],
    };
    pub const SOUND: Icon = Icon {
        lines: &[&[[4.0, 10.0], [4.0, 14.0]], &[[8.0, 7.0], [8.0, 17.0]], &[[12.0, 4.0], [12.0, 20.0]], &[[16.0, 8.0], [16.0, 16.0]], &[[20.0, 10.5], [20.0, 13.5]]],
        filled: &[],
    };
    pub const PICTURE: Icon = Icon {
        lines: &[&[[3.5, 5.0], [20.5, 5.0], [20.5, 19.0], [3.5, 19.0], [3.5, 5.0]], &[[5.5, 16.5], [9.5, 11.5], [12.5, 14.5], [15.5, 10.0], [18.5, 14.0]]],
        filled: &[&[[7.0, 8.0], [8.5, 7.0], [10.0, 8.0], [8.5, 9.5]]],
    };
    pub const EMPTY: Icon = Icon {
        lines: &[&[[5.0, 5.0], [9.0, 5.0]], &[[15.0, 5.0], [19.0, 5.0], [19.0, 9.0]], &[[19.0, 15.0], [19.0, 19.0], [15.0, 19.0]], &[[9.0, 19.0], [5.0, 19.0], [5.0, 15.0]], &[[5.0, 9.0], [5.0, 5.0]]],
        filled: &[],
    };
    pub const LAYER: Icon = Icon {
        lines: &[&[[12.0, 3.5], [21.0, 8.5], [12.0, 13.5], [3.0, 8.5], [12.0, 3.5]], &[[3.0, 13.0], [8.5, 16.0]], &[[18.0, 14.5], [18.0, 21.5]], &[[14.5, 18.0], [21.5, 18.0]]],
        filled: &[],
    };
    pub const NEW_GROUP: Icon = Icon {
        lines: &[&[[12.0, 18.5], [3.5, 18.5], [3.5, 5.5], [9.5, 5.5], [11.5, 8.0], [20.5, 8.0], [20.5, 11.5]], &[[18.0, 14.5], [18.0, 21.5]], &[[14.5, 18.0], [21.5, 18.0]]],
        filled: &[],
    };
    pub const PLACE: Icon = Icon {
        lines: &[&[[4.0, 19.5], [20.0, 19.5]], &[[12.0, 3.5], [12.0, 14.0]], &[[8.0, 10.5], [12.0, 14.5], [16.0, 10.5]]],
        filled: &[],
    };
    pub const PLUS: Icon = Icon { lines: &[&[[12.0, 5.0], [12.0, 19.0]], &[[5.0, 12.0], [19.0, 12.0]]], filled: &[] };
    pub const RENDER: Icon = Icon {
        lines: &[&[[3.5, 5.0], [20.5, 5.0], [20.5, 19.0], [3.5, 19.0], [3.5, 5.0]], &[[7.5, 5.0], [7.5, 19.0]], &[[3.5, 9.7], [7.5, 9.7]], &[[3.5, 14.3], [7.5, 14.3]]],
        filled: &[&[[11.5, 8.8], [17.0, 12.0], [11.5, 15.2]]],
    };
    pub const SCRUB: Icon = Icon {
        lines: &[&[[15.5, 8.5], [17.0, 12.0], [15.5, 15.5]], &[[18.5, 6.0], [20.8, 12.0], [18.5, 18.0]]],
        filled: &[&[[3.5, 9.5], [7.0, 9.5], [7.0, 14.5], [3.5, 14.5]], &[[7.0, 9.5], [12.5, 5.0], [12.5, 19.0], [7.0, 14.5]]],
    };
    pub const NEW_CEL: Icon = Icon {
        lines: &[&[[12.0, 20.0], [5.0, 20.0], [5.0, 4.0], [14.0, 4.0], [19.0, 9.0], [19.0, 12.0]], &[[17.5, 14.5], [17.5, 21.5]], &[[14.0, 18.0], [21.0, 18.0]]],
        filled: &[],
    };
}
