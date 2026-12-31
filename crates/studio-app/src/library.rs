//! The Node Library: every node there is, with what it does. A node is dragged
//! into the graph or onto the timeline, or added with a double click.

use crate::controls::paint_icon;
use crate::graph::Item;
use crate::search::{Entry, found};
use crate::theme;
use eframe::egui::{self, Align2, FontId, Rect, Sense, Ui, pos2, vec2};
use std::collections::BTreeSet;
use studio_compiler::{NodeType, Registry, Role};

const ROW: f32 = 24.0;
const FAVORITES: &str = "Favorites";
const STAR: studio_compiler::Icon = studio_compiler::Icon {
    lines: &[&[
        [12.0, 3.5], [14.6, 9.0], [20.6, 9.7], [16.1, 13.7], [17.4, 19.7], [12.0, 16.7], [6.6, 19.7], [7.9, 13.7], [3.4, 9.7], [9.4, 9.0], [12.0, 3.5],
    ]],
    filled: &[],
};

#[derive(Default)]
pub struct Library {
    text: String,
    /// The type that the description at the bottom is about.
    chosen: Option<String>,
    /// Headings that are closed.
    closed: BTreeSet<String>,
    /// Types that also come first, by their IDs. Kept between sessions.
    pub favorites: BTreeSet<String>,
}

/// The color that tells what a node is for, as in the graph.
fn color(kind: &dyn NodeType) -> egui::Color32 {
    match (kind.role(), kind.in_drawing()) {
        (_, true) | (Role::Source, _) => theme::DRAWING,
        (Role::Value | Role::Composite, _) => theme::GROUP,
        _ => theme::EFFECT,
    }
}

impl Library {
    /// Returns a node that the user wants to add.
    pub fn ui(&mut self, ui: &mut Ui, registry: &Registry) -> Option<Item> {
        let mut add = None;
        let kinds: Vec<&dyn NodeType> = registry.newest_types().collect();
        let entries: Vec<Entry> = kinds.iter().map(|k| Entry::of(*k)).collect();
        egui::Frame::NONE.inner_margin(8.0).show(ui, |ui| {
            let search = egui::TextEdit::singleline(&mut self.text).hint_text("Search nodes...").desired_width(f32::INFINITY);
            ui.add(search);
            // What a node does counts as well, after its name and heading.
            let mut groups: Vec<(&str, Vec<usize>)> = found(&entries, &self.text);
            let wanted = self.text.trim().to_lowercase();
            if wanted.is_empty() {
                let favorites: Vec<usize> = (0..kinds.len()).filter(|i| self.favorites.contains(kinds[*i].id())).collect();
                if !favorites.is_empty() {
                    groups.insert(0, (FAVORITES, favorites));
                }
            } else {
                let known: BTreeSet<usize> = groups.iter().flat_map(|g| &g.1).copied().collect();
                let more: Vec<usize> = (0..kinds.len()).filter(|i| !known.contains(i) && kinds[*i].about().to_lowercase().contains(&wanted)).collect();
                if !more.is_empty() {
                    groups.push(("Mentioned", more));
                }
            }
            ui.add_space(4.0);
            let chosen = self.chosen.as_ref().and_then(|id| kinds.iter().find(|k| k.id() == id)).copied();
            let below = if chosen.is_some() { 84.0 } else { 0.0 };
            egui::ScrollArea::vertical().auto_shrink(false).max_height((ui.available_height() - below).max(40.0)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if groups.is_empty() {
                    ui.weak("Nothing found");
                }
                for (group, all) in groups {
                    let open = !wanted.is_empty() || !self.closed.contains(group);
                    if heading(ui, group, all.len(), open).clicked() && !self.closed.remove(group) {
                        self.closed.insert(group.into());
                    }
                    for i in all.into_iter().filter(|_| open) {
                        self.row(ui, group, kinds[i], &mut add);
                    }
                }
            });
            if let Some(kind) = chosen {
                ui.separator();
                ui.strong(kind.label());
                ui.add(egui::Label::new(egui::RichText::new(kind.about()).color(theme::WEAK).size(11.5)).wrap());
            }
        });
        add
    }

    fn row(&mut self, ui: &mut Ui, group: &str, kind: &dyn NodeType, add: &mut Option<Item>) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, kind.label()));
        if !ui.is_rect_visible(rect) {
            return;
        }
        let chosen = self.chosen.as_deref() == Some(kind.id());
        theme::paint_row(ui, rect, &response, chosen);
        let painter = ui.painter_at(rect);
        painter.circle_filled(pos2(rect.left() + 14.0, rect.center().y), 3.5, color(kind));
        painter.text(pos2(rect.left() + 26.0, rect.center().y), Align2::LEFT_CENTER, kind.label(), FontId::proportional(12.5), theme::TEXT);
        let favorite = self.favorites.contains(kind.id());
        let hovered = ui.rect_contains_pointer(rect);
        if favorite && group != FAVORITES || hovered {
            let place = Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(22.0, ROW));
            let star = ui.interact(place, response.id.with("favorite"), Sense::click());
            paint_icon(&painter, place.center(), 0.6, &STAR, if favorite { theme::ACCENT } else if star.hovered() { theme::STRONG } else { theme::WEAK });
            if star.on_hover_text(if favorite { "Not a favorite any more" } else { "Keep at the top, as a favorite" }).clicked() && !self.favorites.remove(kind.id()) {
                self.favorites.insert(kind.id().into());
            }
        }
        if response.clicked() || response.drag_started() {
            self.chosen = Some(kind.id().into());
        }
        if response.double_clicked() {
            *add = Some(Item::Kind(kind.id().into()));
        }
        carry(ui, &response, Item::Kind(kind.id().into()), kind.label());
        response.on_hover_text(format!("{}\nDrag it into the graph or onto the timeline, or double-click to add it", kind.about()).trim_start());
    }
}

/// A heading that opens and closes what is under it.
pub fn heading(ui: &mut Ui, text: &str, count: usize, open: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW + 2.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, text));
    let color = if response.hovered() { theme::TEXT } else { theme::WEAK };
    let (at, painter) = (pos2(rect.left() + 7.0, rect.center().y), ui.painter_at(rect));
    let corners = if open { [vec2(-4.0, -2.0), vec2(4.0, -2.0), vec2(0.0, 3.0)] } else { [vec2(-2.0, -4.0), vec2(3.0, 0.0), vec2(-2.0, 4.0)] };
    painter.add(egui::Shape::convex_polygon(corners.map(|c| at + c).to_vec(), color, egui::Stroke::NONE));
    painter.text(pos2(rect.left() + 17.0, at.y), Align2::LEFT_CENTER, text.to_uppercase(), theme::bold(10.0), color);
    painter.text(pos2(rect.right() - 6.0, at.y), Align2::RIGHT_CENTER, count, FontId::proportional(10.5), theme::WEAK);
    response
}

/// Lets something be dragged to another panel. Its name follows the pointer.
pub fn carry<T: std::any::Any + Send + Sync>(ui: &Ui, response: &egui::Response, item: T, name: &str) {
    if response.drag_started_by(egui::PointerButton::Primary) {
        egui::DragAndDrop::set_payload(ui.ctx(), item);
    }
    if response.dragged() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        egui::DragAndDrop::clear_payload(ui.ctx());
    }
    if response.dragged()
        && egui::DragAndDrop::has_payload_of_type::<T>(ui.ctx())
        && let Some(at) = ui.input(|i| i.pointer.latest_pos())
    {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, response.id));
        let text = painter.layout_no_wrap(name.into(), theme::bold(12.0), theme::STRONG);
        let place = Rect::from_min_size(at + vec2(12.0, 8.0), text.size() + vec2(18.0, 10.0));
        painter.rect(place, 6.0, theme::RAISED, egui::Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
        painter.galley(place.min + vec2(9.0, 5.0), text, theme::STRONG);
    }
}
