//! Tags: their colors, the row of dots to pick one, and the list over the picture
//! of what is tagged in the selected group.

use crate::controls::paint_icon;
use crate::menu::{Nodes, Pick};
use crate::theme::{self, ACCENT, BACK, STRONG, TEXT, WEAK};
use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use studio_model::Tag;

pub fn color(tag: Tag) -> Color32 {
    let [r, g, b] = match tag {
        Tag::Strawberry => [255, 115, 151],
        Tag::Orange => [255, 159, 69],
        Tag::Lemon => [255, 221, 87],
        Tag::Lime => [155, 219, 90],
        Tag::Mint => [53, 199, 176],
        Tag::Blueberry => [90, 162, 255],
        Tag::Grape => [179, 136, 255],
        Tag::Vanilla => [255, 241, 244],
    };
    Color32::from_rgb(r, g, b)
}

/// The dot of a tag. Its dark edge keeps it visible on any color.
pub fn paint_dot(painter: &Painter, at: Pos2, radius: f32, color: Color32) {
    painter.circle_filled(at, radius * 1.25, BACK.gamma_multiply(color.a() as f32 / 255.0));
    painter.circle_filled(at, radius, color);
}

fn last_id() -> egui::Id {
    egui::Id::unique("the last tag")
}

/// The color that was used last, which the T key gives.
pub fn last(ctx: &egui::Context) -> Tag {
    ctx.data(|d| d.get_temp(last_id())).unwrap_or_default()
}

pub fn remember(ctx: &egui::Context, tag: Tag) {
    ctx.data_mut(|d| d.insert_temp(last_id(), tag));
}

/// The room for one dot in a menu.
const DOT: f32 = 23.0;

/// A row of dots in a menu, given the tags of what is selected. Returns the one
/// that was picked, where `Some(None)` takes the tags away.
pub fn row(ui: &mut Ui, keys: &str, now: &[Option<Tag>]) -> Option<Option<Tag>> {
    let same = now.first().filter(|first| now.iter().all(|t| t == *first)).copied();
    let name = match same {
        Some(tag) => tag.map_or("None", Tag::label),
        None if now.is_empty() => "",
        None => "Several",
    };
    // At the ends of the menu, without making it wider.
    let (rect, _) = ui.allocate_exact_size(vec2(DOT * 9.0, 18.0), Sense::hover());
    let (pad, right) = (ui.spacing().button_padding.x, ui.min_rect().right().max(rect.right()));
    let text = if name.is_empty() { "Tag".into() } else { format!("Tag: {name}") };
    let font = egui::TextStyle::Button.resolve(ui.style());
    ui.painter().text(pos2(rect.left() + pad, rect.center().y), Align2::LEFT_CENTER, text, font.clone(), TEXT);
    ui.painter().text(pos2(right - pad, rect.center().y), Align2::RIGHT_CENTER, keys, font, WEAK);
    let mut picked = None;
    ui.add_enabled_ui(!now.is_empty(), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for tag in std::iter::once(None).chain(Tag::ALL.map(Some)) {
                let (rect, response) = ui.allocate_exact_size(vec2(DOT, 24.0), Sense::click());
                let (on, label) = (same == Some(tag), tag.map_or("No tag", Tag::label));
                response.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, label));
                theme::paint_button(ui, rect, &response, false);
                let (painter, at) = (ui.painter(), rect.center());
                match tag {
                    Some(tag) => paint_dot(painter, at, 6.0, color(tag)),
                    None => drop(painter.circle_stroke(at, 5.5, Stroke::new(1.3, WEAK))),
                }
                if on {
                    painter.circle_stroke(at, 9.0, Stroke::new(1.6, STRONG));
                }
                if response.on_hover_text(label).clicked() {
                    picked = Some(tag);
                }
            }
        });
    });
    if let Some(Some(tag)) = picked {
        remember(ui.ctx(), tag);
    }
    picked
}

/// What was done with the list.
pub enum Answer {
    /// To the group around this one.
    Up,
    /// An index into the nodes.
    Picked(usize),
}

const ROW: f32 = 26.0;

/// The list over the picture, at its right. `up` is the name of the group around
/// this one, if there is one to go to. `state` tells for each node whether it is
/// selected, and whether it opens a list of its own. Also returns the area it
/// takes up.
pub fn list(ui: &Ui, view: Rect, title: &str, up: Option<&str>, nodes: &Nodes, state: impl Fn(&Pick) -> (bool, bool)) -> (Option<Answer>, Rect) {
    let mut answer = None;
    let area = egui::Area::new(ui.scope_id().with("tagged")).order(egui::Order::Middle).pivot(Align2::RIGHT_TOP).fixed_pos(view.right_top() + vec2(-10.0, 10.0));
    let area = area.constrain_to(view).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).inner_margin(6).show(ui, |ui| {
            // As wide as the longest name, up to a point.
            let measure = |text: &str, size: f32| ui.painter().layout_no_wrap(text.into(), FontId::proportional(size), TEXT).size().x;
            let widest = nodes.iter().map(|n| measure(&n.0.name, 12.5) + 50.0).fold(measure(title, 11.0) + 36.0, f32::max);
            ui.set_width(widest.clamp(84.0, 180.0_f32.min(view.width() / 2.0).max(84.0)));
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                match up {
                    Some(up) => {
                        let (rect, back) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                        back.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Up to {up}")));
                        let color = theme::paint_button(ui, rect, &back, false);
                        paint_icon(ui.painter(), rect.center(), 0.55, &theme::icons::BACK, color);
                        if back.on_hover_text(format!("Up to {up}")).clicked() {
                            answer = Some(Answer::Up);
                        }
                    }
                    None => drop(ui.allocate_exact_size(vec2(3.0, 20.0), Sense::hover())),
                }
                ui.add(egui::Label::new(egui::RichText::new(title).size(11.0).color(WEAK)).truncate());
            });
            if nodes.is_empty() {
                ui.weak(" Nothing tagged");
            }
            // The area still has the size of the list before, which could be shorter.
            let height = (nodes.len() as f32 * (ROW + 2.0)).min(view.height() - 70.0).max(0.0);
            egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
                for (i, (entry, pick)) in nodes.iter().enumerate() {
                    let (on, opens) = state(pick);
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                    response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &*entry.name));
                    let ink = theme::paint_button(ui, rect, &response, false);
                    let painter = ui.painter();
                    if on {
                        painter.rect(rect, 6.0, ACCENT.gamma_multiply(0.24), Stroke::new(1.0, ACCENT), StrokeKind::Inside);
                    }
                    if let Some(tag) = entry.tag {
                        paint_dot(painter, pos2(rect.left() + 13.0, rect.center().y), 4.8, color(tag));
                    }
                    let ink = if on { STRONG } else { ink };
                    let mut job = egui::text::LayoutJob::simple_singleline(entry.name.clone(), FontId::proportional(12.5), ink);
                    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 46.0).max(1.0));
                    let text = painter.layout_job(job);
                    painter.galley(pos2(rect.left() + 26.0, rect.center().y - text.size().y / 2.0), text, ink);
                    if opens {
                        paint_icon(painter, pos2(rect.right() - 11.0, rect.center().y), 0.5, &theme::icons::FORWARD, WEAK);
                    }
                    if response.clicked() {
                        answer = Some(Answer::Picked(i));
                    }
                }
            });
        });
    });
    (answer, area.response.rect)
}
