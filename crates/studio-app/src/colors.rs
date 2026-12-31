//! The project's named colors in a color picker: the groups on top, the colors of
//! one of them below, and a wheel to change the one that is chosen.
//!
//! Nothing here changes the project. Changes are collected, and the program
//! applies them after everything has been drawn, so that they can be undone.

use crate::controls::paint_icon;
use crate::library::carry;
use crate::panels::name_field;
use crate::picker::{Picker, checks, on_screen};
use crate::theme;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::collections::{BTreeSet, HashMap};
use studio_compiler::color::to_linear;
use studio_compiler::pickers::WHEEL;
use studio_compiler::{Icon, PickerInput, Swatches, icons};
use studio_model::commands::{self as cmd, Refused};
use studio_model::json::Object;
use studio_model::{ColorModel, ColorModels, Id, NamedColor, Transaction, sorted_models};

const LIST: Icon = Icon {
    lines: &[&[[10.0, 6.0], [20.0, 6.0]], &[[10.0, 12.0], [20.0, 12.0]], &[[10.0, 18.0], [20.0, 18.0]]],
    filled: &[&[[4.0, 4.5], [7.0, 4.5], [7.0, 7.5], [4.0, 7.5]], &[[4.0, 10.5], [7.0, 10.5], [7.0, 13.5], [4.0, 13.5]], &[[4.0, 16.5], [7.0, 16.5], [7.0, 19.5], [4.0, 19.5]]],
};
const SQUARES: Icon = Icon {
    lines: &[],
    filled: &[&[[4.0, 4.0], [11.0, 4.0], [11.0, 11.0], [4.0, 11.0]], &[[13.0, 4.0], [20.0, 4.0], [20.0, 11.0], [13.0, 11.0]], &[[4.0, 13.0], [11.0, 13.0], [11.0, 20.0], [4.0, 20.0]], &[[13.0, 13.0], [20.0, 13.0], [20.0, 20.0], [13.0, 20.0]]],
};

const ROW: f32 = 25.0;
/// The size of a color without its name.
const SQUARE: f32 = 26.0;
/// The room that the wheel and what belongs to it need.
const WHEEL_HEIGHT: f32 = 330.0;
/// The width of the window with the wheel.
const WINDOW: f32 = 240.0;
/// The most colors of a group that show beside its name.
const STRIP: usize = 7;

/// A color or a group that is dragged.
#[derive(Clone, PartialEq)]
enum Carried {
    Color(Id),
    Group(Id),
}

/// A field for a name, in the picker with this ID.
struct Naming {
    asker: egui::Id,
    /// A color or a group.
    id: Id,
    text: String,
    /// It just opened, so it may have to be scrolled to.
    fresh: bool,
}

/// Something that may be in use, and has to be asked about.
pub struct Deleting {
    pub id: Id,
    pub group: bool,
}

/// What a picker shows of the groups.
#[derive(Clone, Default)]
struct View {
    group: Option<Id>,
    /// The color that was chosen last. When it changes, its group shows.
    chosen: Option<Id>,
}

type Make = Box<dyn FnOnce(&ColorModels) -> Result<Transaction, Refused>>;

/// A change to the colors as they are once the ones before it are done.
pub struct Change {
    /// Changes with the same key become one step.
    merge: Option<Id>,
    make: Make,
}

impl Change {
    pub fn make(self, all: &ColorModels) -> Result<Transaction, Refused> {
        let change = (self.make)(all)?;
        Ok(match &self.merge {
            Some(key) => change.merged(key),
            None => change,
        })
    }
}

/// The state of the lists of named colors, in every picker.
#[derive(Default)]
pub struct Colors {
    /// Show only the colors, without their names. Kept between sessions.
    pub squares: bool,
    /// Whether the wheel shows.
    editing: bool,
    views: HashMap<egui::Id, View>,
    naming: Option<Naming>,
    /// Where the wheel is for a color. A gray one has no hue of its own.
    wheel: Option<(Id, Object)>,
    /// The code of a color while it is typed.
    code: Option<(Id, String)>,
    changes: Vec<Change>,
    /// The color to scroll to.
    reveal: Option<Id>,
    /// A new color that a picker chooses once it is there.
    select: Option<(egui::Id, Id)>,
    pub deleting: Option<Deleting>,
}

impl Colors {
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }
    fn change(&mut self, make: impl FnOnce(&ColorModels) -> Result<Transaction, Refused> + 'static) {
        self.changes.push(Change { merge: None, make: Box::new(make) });
    }

    /// The color that a picker was going to choose, and its group.
    pub fn arrived(&mut self, asker: egui::Id, all: &ColorModels) -> Option<(Id, Id)> {
        let (_, id) = self.select.as_ref().filter(|s| s.0 == asker)?;
        let group = cmd::group_of(all, id, id)?.0.clone();
        self.select.take().map(|(_, id)| (group, id))
    }

    pub fn is_naming(&self, asker: egui::Id) -> bool {
        self.naming.as_ref().is_some_and(|n| n.asker == asker)
    }
    /// Keeps a name that is being typed, when its picker closes.
    pub fn finish(&mut self, asker: egui::Id) {
        if let Some(naming) = self.naming.take_if(|n| n.asker == asker) {
            self.name(naming.id, naming.text.trim().into());
        }
    }
    fn name(&mut self, id: Id, name: String) {
        if !name.is_empty() {
            self.change(move |all| if all.contains_key(&id) { cmd::rename_color_group(all, &id, &name) } else { cmd::rename_color(all, &id, &name) });
        }
    }
    fn start_naming(&mut self, asker: egui::Id, id: &Id, text: &str) {
        self.naming = Some(Naming { asker, id: id.clone(), text: text.into(), fresh: true });
    }

    /// Adds a color to the group that shows, or to a first one. Then it is
    /// chosen, and can get a name and be changed right away.
    pub fn add(&mut self, asker: egui::Id, all: &ColorModels, rgba: [f32; 4]) {
        let shown = self.views.get(&asker).and_then(|v| v.group.clone()).filter(|g| all.contains_key(g));
        let group = shown.or_else(|| sorted_models(all).first().map(|g| g.0.clone())).unwrap_or_else(|| Id::new("cm"));
        let id = Id::new("k");
        self.select = Some((asker, id.clone()));
        self.start_naming(asker, &id, "");
        self.editing = true;
        self.change(move |all| cmd::add_color(all, &group, &id, None, rgba));
    }

    fn add_group(&mut self, asker: egui::Id) {
        let id = Id::new("cm");
        self.views.entry(asker).or_default().group = Some(id.clone());
        self.start_naming(asker, &id, "");
        self.change(move |all| Ok(cmd::add_color_group(all, &id, &cmd::free_group_name(all))));
    }

    /// The field for a name, if this is what gets one.
    fn name_here(&mut self, ui: &mut Ui, place: Rect, asker: egui::Id, id: &Id, now: &str) -> bool {
        let Some(naming) = self.naming.as_mut().filter(|n| n.asker == asker && n.id == *id) else { return false };
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt(("name", id.as_str())));
        if std::mem::take(&mut naming.fresh) {
            inner.scroll_to_rect(place, None);
        }
        if let Some(name) = name_field(&mut inner, &mut naming.text, now) {
            let id = self.naming.take().map(|n| n.id);
            if let Some(id) = id.filter(|_| name != now) {
                self.name(id, name);
            }
        }
        true
    }
}

/// A color as it is written elsewhere, such as `#FF7397`.
pub fn code(rgba: [f32; 4]) -> String {
    let [r, g, b, _] = on_screen([rgba[0], rgba[1], rgba[2], 1.0]).to_array();
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Reads one, also without the `#` or with only three digits.
fn read_code(text: &str) -> Option<[f32; 3]> {
    let text = text.trim().trim_start_matches('#');
    if !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let long = match text.len() {
        3 => text.chars().flat_map(|c| [c, c]).collect(),
        6 => text.to_string(),
        _ => return None,
    };
    let part = |i: usize| u8::from_str_radix(&long[i..i + 2], 16).ok().map(|n| to_linear(f32::from(n) / 255.0));
    Some([part(0)?, part(2)?, part(4)?])
}

/// A color with round corners. What is behind it shows through.
fn paint_color(ui: &Ui, rect: Rect, rgba: [f32; 4], round: f32) {
    if rgba[3] < 1.0 {
        checks(ui, rect);
    }
    ui.painter().rect_filled(rect, round, on_screen(rgba));
    ui.painter().rect_stroke(rect, round, Stroke::new(1.0, Color32::from_white_alpha(50)), StrokeKind::Inside);
}

fn small(ui: &mut Ui, icon: &Icon, name: &str, on: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, name));
    let color = theme::paint_button(ui, rect, &response, false);
    paint_icon(ui.painter(), rect.center(), 0.6, icon, if on { theme::ACCENT } else { color });
    response.on_hover_text(name)
}

/// What is dragged over a list, if it is one of these things.
fn over(ui: &Ui, area: Rect) -> Option<(Carried, egui::Pos2)> {
    let carried = egui::DragAndDrop::payload::<Carried>(ui.ctx())?;
    let at = ui.input(|i| i.pointer.latest_pos()).filter(|p| area.contains(*p))?;
    Some((Carried::clone(&carried), at))
}
/// Whether it is let go on this redraw.
fn dropped(ui: &Ui) -> bool {
    let released = ui.input(|i| i.pointer.any_released());
    if released {
        egui::DragAndDrop::clear_payload(ui.ctx());
    }
    released
}
/// Whether moving something in a list to a place changes the list.
fn moves(from: Option<usize>, to: usize) -> bool {
    from.is_none_or(|from| to != from && to != from + 1)
}

impl Picker {
    /// The groups and their colors. `now` is the color as it is without a name.
    pub fn names(&mut self, ui: &mut Ui, id: usize, chosen: Option<(Id, Id)>, now: [f32; 4], asker: egui::Id, swatches: &Swatches, room: Vec2, out: &mut Vec<PickerInput>) {
        let all = swatches.models;
        if all.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new("Named colors belong to the whole project. When you change one, everything that uses it follows.").color(theme::WEAK)).wrap());
            ui.add_space(6.0);
            if theme::main_button(ui, "New color").on_hover_text("Keep the color in use under a name").clicked() {
                self.named.add(asker, all, now);
            }
            return;
        }
        let groups = sorted_models(all);
        let mut view = self.named.views.get(&asker).cloned().unwrap_or_default();
        let color = chosen.as_ref().map(|c| &c.1);
        if view.chosen.as_ref() != color {
            view.chosen = color.cloned();
            view.group = chosen.as_ref().map(|c| c.0.clone()).or(view.group);
            self.named.reveal = color.cloned();
        }
        // One that was just added isn't there yet.
        let waiting = self.named.naming.as_ref().is_some_and(|n| Some(&n.id) == view.group.as_ref());
        if view.group.as_ref().is_none_or(|g| !all.contains_key(g)) && !waiting {
            view.group = groups.first().map(|g| g.0.clone());
        }
        self.named.views.insert(asker, view.clone());

        let popup = room.y.is_finite();
        let whole = ui.available_height();
        ui.horizontal(|ui| {
            theme::title(ui, "Color groups");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if small(ui, &theme::icons::PLUS, "New group", false).clicked() {
                    self.named.add_group(asker);
                }
            });
        });
        let height = if popup { ROW * 3.4 } else { (whole * 0.25).clamp(ROW * 3.4, ROW * 8.4) };
        egui::ScrollArea::vertical().id_salt(("color groups", asker)).auto_shrink([false, true]).max_height(height).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.groups(ui, &groups, view.group.as_ref(), asker);
        });
        ui.separator();
        let Some((group, model)) = view.group.as_ref().and_then(|g| all.get_key_value(g)) else { return };

        let found = color.and_then(|c| Some((c, model.colors.get(c)?)));
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 132.0).max(30.0);
            ui.scope(|ui| {
                ui.set_max_width(width);
                ui.set_min_width(width);
                let name = egui::RichText::new(&model.name).font(theme::bold(12.5)).color(theme::STRONG);
                ui.add(egui::Label::new(name).truncate());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let start = found.map_or(now, |c| c.1.rgba);
                if theme::button(ui, &theme::icons::PLUS, "Color", false).on_hover_text("New color, which starts as a copy of the one in use").clicked() {
                    self.named.add(asker, all, start);
                }
                let (icon, text) = if self.named.squares { (&LIST, "Show the names") } else { (&SQUARES, "Show only the colors") };
                if small(ui, icon, text, false).clicked() {
                    self.named.squares = !self.named.squares;
                }
                let edit = ui.add_enabled_ui(found.is_some(), |ui| small(ui, &icons::PENCIL, "Change the chosen color", self.named.editing && found.is_some())).inner;
                if edit.clicked() {
                    self.named.editing = !self.named.editing;
                    self.named.reveal = color.cloned();
                }
            });
        });
        let editing = self.named.editing && found.is_some();
        // A panel that is too low for both has the wheel in a window beside it.
        let below = editing && (popup || whole > WHEEL_HEIGHT + ROW * 12.0);
        let height = match (popup, below) {
            (true, false) => ROW * 8.4,
            (true, true) => ROW * 3.4,
            (false, _) => (ui.available_height() - if below { WHEEL_HEIGHT } else { 8.0 }).max(ROW * 3.4),
        };
        // A new list for each group, which starts at its top.
        let list = egui::ScrollArea::vertical().id_salt(("colors", asker, group.as_str())).auto_shrink([false, popup || below]).max_height(height);
        list.show(ui, |ui| self.colors(ui, id, &groups, group, model, color, asker, out));
        let Some((color, named)) = found.filter(|_| editing) else { return };
        if below {
            ui.separator();
            return self.edit(ui, color, named, asker, swatches, room);
        }
        let (panel, mut open) = (ui.clip_rect(), true);
        let left = if panel.left() > WINDOW + 40.0 { panel.left() - WINDOW - 40.0 } else { panel.right() + 12.0 };
        let window = egui::Window::new("Change color").id(egui::Id::unique(("change color", asker))).order(egui::Order::Foreground);
        window.default_pos(pos2(left, panel.top())).default_width(WINDOW).collapsible(false).resizable(false).open(&mut open).show(ui.ctx(), |ui| {
            ui.set_width(WINDOW);
            self.edit(ui, color, named, asker, swatches, vec2(WINDOW, room.y));
        });
        self.named.editing = open;
    }

    fn groups(&mut self, ui: &mut Ui, groups: &[(&Id, &ColorModel)], shown: Option<&Id>, asker: egui::Id) {
        let mut rects = vec![];
        for (id, model) in groups {
            let (rect, row) = ui.push_id(id.as_str(), |ui| ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag())).inner;
            rects.push(rect);
            row.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, shown == Some(*id), &model.name));
            theme::paint_row(ui, rect, &row, shown == Some(*id));
            let count = model.colors.len();
            let text = ui.painter().text(pos2(rect.right() - 7.0, rect.center().y), Align2::RIGHT_CENTER, count, FontId::proportional(10.5), theme::WEAK);
            // The first few colors tell groups apart faster than their names.
            let (cell, first) = (vec2(8.0, 12.0), model.sorted());
            let strip = first.len().min(STRIP);
            let left = rect.right() - 30.0 - cell.x * strip as f32;
            for (i, (_, color)) in first.iter().take(strip).enumerate() {
                let place = Rect::from_min_size(pos2(left + i as f32 * cell.x, rect.center().y - cell.y / 2.0), cell);
                let (a, b) = (if i == 0 { 3 } else { 0 }, if i + 1 == strip { 3 } else { 0 });
                let [r, g, b2, _] = color.rgba;
                ui.painter().rect_filled(place, CornerRadius { nw: a, sw: a, ne: b, se: b }, on_screen([r, g, b2, 1.0]));
            }
            let whole = Rect::from_min_size(pos2(left, rect.center().y - cell.y / 2.0), vec2(cell.x * strip as f32, cell.y));
            ui.painter().rect_stroke(whole, 3.0, Stroke::new(1.0, Color32::from_white_alpha(if strip > 0 { 40 } else { 0 })), StrokeKind::Inside);
            let place = Rect::from_min_max(pos2(rect.left() + 8.0, rect.top()), pos2(left.min(text.left()) - 6.0, rect.bottom()));
            if self.named.name_here(ui, place.shrink2(vec2(0.0, 1.0)), asker, id, &model.name) {
                continue;
            }
            let color = if shown == Some(*id) { theme::STRONG } else { theme::TEXT };
            ui.painter_at(place).text(pos2(place.left(), rect.center().y), Align2::LEFT_CENTER, &model.name, FontId::proportional(12.5), color);
            carry(ui, &row, Carried::Group((*id).clone()), &model.name);
            if row.double_clicked() {
                self.named.start_naming(asker, id, &model.name);
            }
            if (row.clicked() || row.secondary_clicked())
                && let Some(view) = self.named.views.get_mut(&asker)
            {
                view.group = Some((*id).clone());
            }
            row.context_menu(|ui| {
                ui.set_min_width(130.0);
                if ui.button("Rename").clicked() {
                    self.named.start_naming(asker, id, &model.name);
                }
                if ui.button("Duplicate").on_hover_text("With its colors, to change them for a night scene or another costume").clicked() {
                    let (id, new) = ((*id).clone(), Id::new("cm"));
                    self.named.change(move |all| cmd::copy_color_group(all, &id, &new));
                }
                if ui.button("Delete").clicked() {
                    self.named.deleting = Some(Deleting { id: (*id).clone(), group: true });
                }
            });
            row.on_hover_text("Double-click to rename. Drag to move it, or drop colors on it");
        }
        let area = rects.iter().copied().reduce(Rect::union).unwrap_or(Rect::NOTHING).intersect(ui.clip_rect());
        match over(ui, area) {
            Some((Carried::Color(color), at)) => {
                let Some(i) = rects.iter().position(|r| r.contains(at)).filter(|i| !groups[*i].1.colors.contains_key(&color)) else { return };
                ui.painter().rect_stroke(rects[i], 4.0, Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
                if dropped(ui) {
                    let to = groups[i].0.clone();
                    self.named.change(move |all| cmd::move_color(all, &color, &to, usize::MAX));
                }
            }
            Some((Carried::Group(group), at)) => {
                let to = rects.iter().filter(|r| r.center().y < at.y).count();
                if !moves(groups.iter().position(|g| *g.0 == group), to) {
                    return;
                }
                let y = rects.get(to).map_or(area.bottom() - 1.0, |r| r.top());
                ui.painter().hline(area.x_range(), y, Stroke::new(2.0, theme::ACCENT));
                if dropped(ui) {
                    self.named.change(move |all| cmd::move_color_group(all, &group, to));
                }
            }
            None => {}
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn colors(&mut self, ui: &mut Ui, widget: usize, groups: &[(&Id, &ColorModel)], group: &Id, model: &ColorModel, chosen: Option<&Id>, asker: egui::Id, out: &mut Vec<PickerInput>) {
        let all = model.sorted();
        // A name is typed in a row, so the list shows meanwhile.
        let naming = self.named.naming.as_ref().is_some_and(|n| n.asker == asker && model.colors.contains_key(&n.id));
        let squares = self.named.squares && !naming;
        let mut rects = vec![];
        let start = ui.cursor().min;
        let full = ui.available_width();
        if squares {
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            let columns = ((full + 4.0) / (SQUARE + 4.0)).floor().max(1.0) as usize;
            for line in all.chunks(columns) {
                ui.horizontal(|ui| {
                    for (id, color) in line {
                        let (rect, cell) = ui.push_id(id.as_str(), |ui| ui.allocate_exact_size(Vec2::splat(SQUARE), Sense::click_and_drag())).inner;
                        rects.push(rect);
                        let on = chosen == Some(*id);
                        cell.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &color.name));
                        if on && self.named.reveal.take_if(|r| r == *id).is_some() {
                            ui.scroll_to_rect(rect, None);
                        }
                        paint_color(ui, rect, color.rgba, 4.0);
                        let line = if on { Stroke::new(2.0, Color32::WHITE) } else { Stroke::new(1.0, Color32::from_white_alpha(if cell.hovered() { 160 } else { 0 })) };
                        ui.painter().rect_stroke(rect, 4.0, line, StrokeKind::Inside);
                        if cell.double_clicked() {
                            self.named.editing = true;
                        }
                        self.color_actions(ui, &cell, widget, groups, group, id, color, chosen, asker, out);
                        cell.on_hover_text(format!("{}\n{}", color.name, code(color.rgba)));
                    }
                });
            }
        } else {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (id, color) in &all {
                let (rect, row) = ui.push_id(id.as_str(), |ui| ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag())).inner;
                rects.push(rect);
                self.color_row(ui, rect, row, widget, groups, group, id, color, chosen, asker, out);
            }
        }
        if all.is_empty() {
            ui.add_space(8.0);
            ui.add(egui::Label::new(egui::RichText::new("No colors yet. Add one, or drag some here from another group.").color(theme::WEAK)).wrap());
        }

        let area = Rect::from_min_max(start, pos2(start.x + full, ui.clip_rect().bottom().max(start.y))).intersect(ui.clip_rect());
        let Some((Carried::Color(color), at)) = over(ui, area) else { return };
        let before = |r: &Rect| if squares { at.y < r.top() || at.y <= r.bottom() + 4.0 && at.x < r.center().x } else { at.y < r.center().y };
        let to = rects.iter().position(before).unwrap_or(rects.len());
        if !moves(all.iter().position(|c| *c.0 == color), to) {
            return;
        }
        let line = Stroke::new(2.0, theme::ACCENT);
        match (rects.get(to), rects.last()) {
            (Some(r), _) if squares => drop(ui.painter().vline(r.left() - 2.0, r.y_range(), line)),
            (_, Some(r)) if squares => drop(ui.painter().vline(r.right() + 2.0, r.y_range(), line)),
            (Some(r), _) => drop(ui.painter().hline(area.x_range(), r.top(), line)),
            (_, last) => drop(ui.painter().hline(area.x_range(), last.map_or(area.top(), |r| r.bottom()) - 1.0, line)),
        }
        if dropped(ui) {
            let group = group.clone();
            self.named.change(move |all| cmd::move_color(all, &color, &group, to));
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn color_row(&mut self, ui: &mut Ui, rect: Rect, row: Response, widget: usize, groups: &[(&Id, &ColorModel)], group: &Id, id: &Id, color: &NamedColor, chosen: Option<&Id>, asker: egui::Id, out: &mut Vec<PickerInput>) {
        let on = chosen == Some(id);
        row.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &color.name));
        if on && self.named.reveal.take_if(|r| r == id).is_some() {
            ui.scroll_to_rect(rect, None);
        }
        if !ui.is_rect_visible(rect) && !self.named.naming.as_ref().is_some_and(|n| n.id == *id) {
            return;
        }
        theme::paint_row(ui, rect, &row, on);
        if on {
            ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 1.0, theme::ACCENT);
        }
        let swatch = Rect::from_min_size(pos2(rect.left() + 8.0, rect.center().y - 8.0), vec2(28.0, 16.0));
        paint_color(ui, swatch, color.rgba, 3.0);
        let hovered = ui.rect_contains_pointer(rect) && !egui::DragAndDrop::has_any_payload(ui.ctx());
        let mut right = rect.right() - 7.0;
        if hovered {
            let place = Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(22.0, ROW));
            let edit = ui.interact(place, row.id.with("edit"), Sense::click());
            edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Change {}", color.name)));
            paint_icon(ui.painter(), place.center(), 0.55, &icons::PENCIL, if edit.hovered() { theme::STRONG } else { theme::WEAK });
            if edit.on_hover_text("Change this color").clicked() {
                self.named.editing = !(on && self.named.editing);
                if !on {
                    out.push(PickerInput::Name { id: widget, group: group.clone(), color: id.clone() });
                }
            }
            right = place.left();
        } else if rect.width() > 180.0 {
            right = ui.painter().text(pos2(right, rect.center().y), Align2::RIGHT_CENTER, code(color.rgba), FontId::proportional(10.5), theme::WEAK).left();
        }
        let place = Rect::from_min_max(pos2(swatch.right() + 8.0, rect.top()), pos2(right - 6.0, rect.bottom()));
        if self.named.name_here(ui, place.shrink2(vec2(0.0, 1.0)), asker, id, &color.name) {
            return;
        }
        ui.painter_at(place).text(pos2(place.left(), rect.center().y), Align2::LEFT_CENTER, &color.name, FontId::proportional(12.5), if on { theme::STRONG } else { theme::TEXT });
        if row.double_clicked() {
            if row.interact_pointer_pos().is_some_and(|p| p.x < place.left()) {
                self.named.editing = true;
            } else {
                self.named.start_naming(asker, id, &color.name);
            }
        }
        self.color_actions(ui, &row, widget, groups, group, id, color, chosen, asker, out);
        row.on_hover_text("Double-click the name to rename it, or the color to change it. Drag to move it");
    }

    /// What a color does in both kinds of lists.
    #[expect(clippy::too_many_arguments)]
    fn color_actions(&mut self, ui: &Ui, cell: &Response, widget: usize, groups: &[(&Id, &ColorModel)], group: &Id, id: &Id, color: &NamedColor, chosen: Option<&Id>, asker: egui::Id, out: &mut Vec<PickerInput>) {
        carry(ui, cell, Carried::Color(id.clone()), &color.name);
        let choose = || PickerInput::Name { id: widget, group: group.clone(), color: id.clone() };
        if cell.clicked() && chosen != Some(id) {
            out.push(choose());
        }
        cell.context_menu(|ui| {
            ui.set_min_width(130.0);
            if ui.button("Change color").clicked() {
                self.named.editing = true;
                out.push(choose());
            }
            if ui.button("Rename").clicked() {
                self.named.start_naming(asker, id, &color.name);
            }
            if ui.button("Duplicate").clicked() {
                let (id, new) = (id.clone(), Id::new("k"));
                self.named.change(move |all| cmd::copy_color(all, &id, &new));
            }
            ui.add_enabled_ui(groups.len() > 1, |ui| {
                ui.menu_button("Move to", |ui| {
                    for (to, model) in groups.iter().filter(|g| g.0 != group) {
                        if ui.button(&model.name).clicked() {
                            let (id, to) = (id.clone(), (*to).clone());
                            self.named.change(move |all| cmd::move_color(all, &id, &to, usize::MAX));
                            ui.close();
                        }
                    }
                });
            });
            ui.separator();
            if ui.button("Delete").clicked() {
                self.named.deleting = Some(Deleting { id: id.clone(), group: false });
            }
        });
    }

    /// The wheel for a named color. Everything that uses the color follows.
    fn edit(&mut self, ui: &mut Ui, id: &Id, color: &NamedColor, asker: egui::Id, swatches: &Swatches, room: Vec2) {
        let Some(wheel) = swatches.registry().picker(WHEEL, 1) else { return };
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(34.0, 18.0), Sense::hover());
            paint_color(ui, rect, color.rgba, 3.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut text = self.named.code.take().filter(|c| c.0 == *id).map_or_else(|| code(color.rgba), |c| c.1);
                let field = ui.add(egui::TextEdit::singleline(&mut text).id_salt(("code", asker)).desired_width(78.0));
                if field.lost_focus() {
                    if let Some([r, g, b]) = read_code(&text).filter(|_| text != code(color.rgba) && !ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                        let (id, rgba) = (id.clone(), [r, g, b, color.rgba[3]]);
                        self.named.change(move |all| cmd::set_color(all, &id, rgba));
                    }
                } else if field.has_focus() {
                    self.named.code = Some((id.clone(), text));
                }
                field.on_hover_text("The code of the color, such as #FF7397");
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(egui::RichText::new(&color.name).strong()).truncate()));
            });
        });
        let same = |params: &Object| wheel.resolve(params, swatches).is_ok_and(|now| now.iter().zip(color.rgba).all(|(a, b)| (a - b).abs() < 1e-4));
        let known = self.named.wheel.take().filter(|(of, params)| of == id && same(params));
        let mut params = known.map_or_else(|| wheel.start(color.rgba, swatches), |w| w.1);
        let mut inputs = vec![];
        for widget in wheel.view(&params, swatches) {
            self.widget(ui, widget, asker, room, &mut inputs);
        }
        let mut changed = false;
        for input in inputs {
            if let Some(new) = wheel.input(&params, &input, swatches) {
                (params, changed) = (new, true);
            }
        }
        if changed
            && !same(&params)
            && let Ok(rgba) = wheel.resolve(&params, swatches)
        {
            let (id, merge) = (id.clone(), self.step(ui));
            self.named.changes.push(Change { merge, make: Box::new(move |all| cmd::set_color(all, &id, rgba)) });
        }
        self.named.wheel = Some((id.clone(), params));
    }
}

/// Asks before deleting something that is used. Returns whether to delete it, once
/// the user has decided.
pub fn ask(ui: &Ui, name: &str, group: bool, uses: usize, more_scenes: bool) -> Option<bool> {
    let answer = theme::modal(egui::Id::unique("delete color")).show(ui.ctx(), |ui| {
        ui.set_max_width(340.0);
        ui.strong(format!("Delete {}\"{name}\"?", if group { "the group " } else { "" }));
        ui.add_space(4.0);
        let what = if group { "Its colors are" } else { "It is" };
        let times = if uses == 1 { "once".to_string() } else { format!("{uses} times") };
        ui.label(format!("{what} used {times} in this scene{}.", if more_scenes { ", and maybe in others" } else { "" }));
        ui.weak("What uses a deleted color turns magenta until it gets another one. You can undo this.");
        ui.add_space(8.0);
        ui.horizontal(|ui| (theme::main_button(ui, "Delete").clicked(), ui.button("Cancel").clicked())).inner
    });
    match answer.inner {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => answer.should_close().then_some(false),
    }
}

/// The colors that go when something is deleted, and what it is called.
pub fn goes(all: &ColorModels, what: &Deleting) -> Option<(String, BTreeSet<Id>)> {
    if what.group {
        let model = all.get(&what.id)?;
        return Some((model.name.clone(), model.colors.keys().cloned().collect()));
    }
    let (_, color) = cmd::group_of(all, &what.id, &what.id)?;
    Some((color.name.clone(), [what.id.clone()].into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Open;
    use eframe::egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput};
    use studio_model::{Color, store};

    struct Test {
        open: Open,
        ctx: Context,
        time: f64,
        dir: std::path::PathBuf,
    }

    impl Drop for Test {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Test {
        fn new() -> Test {
            let dir = std::env::temp_dir().join(format!("studio-colors-{}", Id::new("t")));
            std::fs::create_dir(&dir).unwrap();
            let ctx = Context::default();
            theme::install(&ctx);
            let mut t = Test { open: Open::empty(&dir), ctx, time: 0.0, dir };
            t.draw(vec![]);
            t
        }
        /// Draws the Color panel. Returns every text that shows, with its place.
        fn draw(&mut self, events: Vec<Event>) -> Vec<(String, Rect)> {
            self.time += 0.1;
            let screen = Some(Rect::from_min_size(Pos2::ZERO, vec2(340.0, 900.0)));
            let input = RawInput { events, time: Some(self.time), screen_rect: screen, ..RawInput::default() };
            let mut out = self.ctx.run_ui(input, |ui| {
                self.open.color(ui);
                self.open.change_colors(ui);
                self.open.picker.tidy();
            });
            out.textures_delta.clear();
            fn texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                    egui::Shape::Vec(all) => all.iter().for_each(|s| texts(s, out)),
                    _ => {}
                }
            }
            let mut found = vec![];
            out.shapes.iter().for_each(|s| texts(&s.shape, &mut found));
            found
        }
        /// Where a text shows. The last one is in front.
        fn at(&mut self, text: &str) -> Pos2 {
            let all = self.draw(vec![]);
            all.iter().rev().find(|t| t.0 == text).unwrap_or_else(|| panic!("no {text:?} in {all:?}")).1.center()
        }
        fn press(&mut self, pos: Pos2, pressed: bool) {
            self.draw(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
        fn click(&mut self, text: &str) {
            // Long enough after the last one to not be a double click.
            self.time += 1.0;
            let pos = self.at(text);
            self.draw(vec![Event::PointerMoved(pos)]);
            self.press(pos, true);
            self.press(pos, false);
            self.draw(vec![]);
        }
        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.time += 1.0;
            self.draw(vec![Event::PointerMoved(from)]);
            self.press(from, true);
            self.draw(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
            self.draw(vec![Event::PointerMoved(to)]);
            self.press(to, false);
            self.draw(vec![]);
        }
        fn write(&mut self, text: &str) {
            self.draw(vec![]);
            self.draw(vec![Event::Text(text.into())]);
            let key = |pressed| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
            self.draw(vec![key(true), key(false)]);
            self.draw(vec![]);
        }
        fn list(&self) -> String {
            let one = |m: &ColorModel| format!("{}: {}", m.name, m.sorted().iter().map(|c| &*c.1.name).collect::<Vec<_>>().join(" "));
            sorted_models(&self.open.project.color_models).into_iter().map(|(_, m)| one(m)).collect::<Vec<_>>().join(", ")
        }
        /// The color of the Brush, and its name if it has one.
        fn brush(&self) -> ([f32; 4], Option<String>) {
            let (all, color) = (&self.open.project.color_models, self.open.brush_color());
            let name = match &color {
                Color::Picked { params, .. } => params.iter().find(|p| p.0 == "color").map(|p| p.1.as_id().unwrap()),
                _ => None,
            };
            (self.open.compiler.swatches(all).resolve(&color).unwrap(), name.map(|id| cmd::group_of(all, &id, &id).unwrap().1.name.clone()))
        }
    }

    #[test]
    fn colors_are_made_named_and_used_with_a_few_clicks() {
        let mut t = Test::new();
        let (black, _) = t.brush();
        t.click("Named colors");
        // Only looking changes nothing.
        assert_eq!((t.brush(), t.list().as_str()), ((black, None), ""));
        t.click("New color");
        t.write("Ink");
        assert_eq!((t.brush(), t.list().as_str()), ((black, Some("Ink".into())), "Colors: Ink"));
        // Any other color can get a name as well.
        t.click("Color wheel");
        t.click("Add to named colors");
        t.write("");
        assert_eq!((t.brush().1.unwrap().as_str(), t.list().as_str()), ("Color 1", "Colors: Ink Color 1"));
        t.click("Ink");
        assert_eq!(t.brush().1.unwrap(), "Ink");
        // Another code changes the color, and what uses it follows.
        let field = t.at(&code(black));
        t.time += 1.0;
        for _ in 0..2 {
            t.press(field, true);
            t.press(field, false);
        }
        t.write("0f0");
        assert_eq!(t.brush(), ([0.0, 1.0, 0.0, 1.0], Some("Ink".into())));
        t.open.undo(false);
        assert_eq!(t.brush(), (black, Some("Ink".into())));
    }

    #[test]
    fn dragging_arranges_colors_and_groups() {
        let mut t = Test::new();
        t.click("Named colors");
        t.click("New color");
        t.write("Ink");
        for name in ["Skin", "Hair"] {
            t.click("Color");
            t.write(name);
        }
        t.open.picker.named.editing = false;
        t.open.picker.named.add_group(egui::Id::unique("elsewhere"));
        t.draw(vec![]);
        assert_eq!(t.list(), "Colors: Ink Skin Hair, Group 1: ");
        let (hair, ink) = (t.at("Hair"), t.at("Ink"));
        t.drag(hair, ink - vec2(0.0, 6.0));
        assert_eq!(t.list(), "Colors: Hair Ink Skin, Group 1: ");
        // Letting go where it was isn't a step.
        let steps = t.open.editor.history().0.len();
        let ink = t.at("Ink");
        t.drag(ink, ink + vec2(12.0, 2.0));
        assert_eq!(t.open.editor.history().0.len(), steps);
        let (skin, group) = (t.at("Skin"), t.at("Group 1"));
        t.drag(skin, group);
        assert_eq!(t.list(), "Colors: Hair Ink, Group 1: Skin");
        let colors = t.draw(vec![]).iter().find(|x| x.0 == "Colors").unwrap().1.center();
        let group = t.at("Group 1");
        t.drag(group, colors - vec2(0.0, 6.0));
        assert_eq!(t.list(), "Group 1: Skin, Colors: Hair Ink");
    }

    #[test]
    fn undo_and_deleting_leave_tools_with_the_color_they_had() {
        let mut t = Test::new();
        t.click("Named colors");
        t.click("New color");
        t.write("Ink");
        let (before, id) = (t.brush().0, t.open.project.color_models.values().next().unwrap().order[0].clone());
        t.open.save().unwrap();
        let files = |t: &Test| store::load_project(&t.dir).unwrap().value.color_models.len();
        assert_eq!(files(&t), 1);
        // Nothing uses it, so there is no question.
        t.open.picker.named.deleting = Some(Deleting { id, group: false });
        t.draw(vec![]);
        assert_eq!((t.list().as_str(), t.brush()), ("Colors: ", (before, None)));
        t.open.undo(false);
        assert_eq!(t.list(), "Colors: Ink");
        // The name, and then the color with its group.
        t.open.undo(false);
        t.open.undo(false);
        assert_eq!(t.list(), "");
        t.open.save().unwrap();
        assert_eq!(files(&t), 0);
        t.open.undo(true);
        t.open.save().unwrap();
        assert_eq!(files(&t), 1);
    }

    #[test]
    fn every_scene_has_the_same_colors() {
        let mut t = Test::new();
        t.click("Named colors");
        t.click("New color");
        t.write("Ink");
        t.open.new_scene();
        assert_eq!((t.list().as_str(), t.open.editor.scene().colors.len()), ("Colors: Ink", 1));
        t.click("Color");
        t.write("Skin");
        t.open.show_scene(0);
        t.draw(vec![]);
        assert_eq!(t.list(), "Colors: Ink Skin");
        // The steps from before would remove what the other scene added.
        while t.open.editor.undo_label().is_some() {
            t.open.undo(false);
        }
        assert_eq!(t.list(), "Colors: Ink Skin");
    }

    #[test]
    fn codes_are_read_in_every_form() {
        for text in ["#FF7397", "ff7397", " #ff7397 "] {
            let [r, g, b] = read_code(text).unwrap();
            assert_eq!(code([r, g, b, 0.5]), "#FF7397");
        }
        assert_eq!(read_code("#f00"), read_code("ff0000"));
        for bad in ["", "#", "ff", "zzz", "#ff73977", "é1"] {
            assert_eq!(read_code(bad), None, "{bad}");
        }
    }
}
