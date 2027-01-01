//! Smaller panels: the settings of a node, the X-sheet, the drawings of a layer,
//! notes and the history.

use crate::app::Open;
use crate::controls::{Out, Target};
use crate::functions;
use crate::graph::{Item, label};
use crate::menu::Pick;
use crate::theme;
use crate::thumbs;
use crate::timeline;
use eframe::egui::{self, Align2, Color32, FontId, Key, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use studio_compiler::{Found, Media, Want, not_found};
use studio_model::{Cel, Id, Note, Scene, commands as cmd};

/// What these panels remember while a project is open.
#[derive(Default)]
pub struct Panels {
    /// The node that is getting another name.
    naming: Option<(Id, String)>,
    /// The drawing that is.
    renaming: Option<(Id, String)>,
    /// A note that is being changed, by its place in the list.
    note: Option<(usize, String)>,
    /// The frame of a note that has no text yet, so it isn't part of the scene.
    draft: Option<i32>,
    /// The frame that the X-sheet was last drawn for, and how far it was scrolled.
    sheet: Option<(i32, f32)>,
    /// Where the menu of the X-sheet opened.
    cell: Option<(Id, i32)>,
}

const CELL: egui::Vec2 = vec2(86.0, 19.0);
const GUTTER: f32 = 38.0;
/// The most thumbnails to draw for each redraw, so that the program stays quick.
const DRAWN: usize = 4;

/// Text in the middle of a panel that has nothing to show.
fn empty(ui: &mut Ui, text: &str) {
    ui.add_space(20.0);
    ui.vertical_centered(|ui| ui.weak(text));
}

fn margin<R>(ui: &mut Ui, inside: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::NONE.inner_margin(10.0).show(ui, inside).inner
}

/// A field for a new name. Returns it when the user is done, or an empty one to
/// leave things as they are. While it is empty, it shows `hint`.
pub fn name_field(ui: &mut Ui, text: &mut String, hint: &str) -> Option<String> {
    let edit = ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY));
    if edit.lost_focus() {
        let escaped = ui.input(|i| i.key_pressed(Key::Escape));
        return Some(if escaped { String::new() } else { text.trim().to_string() });
    }
    if !edit.has_focus() {
        edit.request_focus();
    }
    None
}

impl Open {
    /// Adds something from the Node Library or the presets where it shows: in the
    /// graph, or else on the timeline.
    pub fn want(&mut self, item: Item) {
        if self.presets.want(item.clone()) {
            return;
        }
        match self.showing {
            (true, _) => self.graph.want(item),
            (_, true) => self.timeline.want(item),
            _ => self.say("Open the graph or the timeline first, from the Window menu"),
        }
    }

    pub fn function_editor(&mut self, ui: &mut Ui) {
        let (scene, target) = (self.editor.scene().clone(), self.target());
        let look = functions::Look { scene: &scene, registry: self.compiler.registry(), node: target.as_ref(), frame: self.frame() };
        for action in self.functions.ui(ui, look) {
            match action {
                functions::Action::Change(change) => {
                    if self.apply(change) {
                        self.hint = None;
                    }
                }
                functions::Action::Seek(frame) => {
                    self.player.pause();
                    self.player.seek(frame);
                }
                functions::Action::Select(target) => self.select_target(target),
                functions::Action::Say(text) => self.say(text),
            }
        }
    }

    fn select_target(&mut self, target: Target) {
        let scene = self.editor.scene();
        let part = scene.nodes.get(&target.id).filter(|n| n.drawing.is_some()).map(|n| n.part());
        let layer = target.layer.clone().or_else(|| Some(scene.layer_of(&cmd::parent(scene, &target.id)?)?.clone()));
        match (part, layer) {
            (Some(kind), Some(layer)) => self.pick(Pick::Part(layer, kind)),
            _ => self.pick(Pick::Node(target.id, target.layer)),
        }
    }

    pub fn properties(&mut self, ui: &mut Ui) {
        let scene = self.editor.scene().clone();
        let Some(target) = self.target() else { return empty(ui, "Select something to see its settings") };
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            margin(ui, |ui| {
                let effect = target.effect(&scene, self.frame());
                let id = effect.as_ref().map_or(&target.id, |e| e.id).clone();
                let row = scene.layers.get(&id).map(|l| (l.name.clone(), "Layer")).or(scene.groups.get(&id).map(|g| (g.name.clone(), "Group")));
                let kind = scene.nodes.get(&id).and_then(|n| self.compiler.registry().get(&n.kind, n.kind_version));
                let name = scene.nodes.get(&id).map(|n| label(self.compiler.registry(), n)).or(row.as_ref().map(|r| r.0.clone())).unwrap_or_default();
                let about = kind.map_or("", |k| k.about()).to_string();
                let sort = kind.map(|k| k.label().to_string()).or(row.map(|r| r.1.to_string())).unwrap_or_default();
                if let Some((_, text)) = self.panels.naming.as_mut().filter(|n| n.0 == id) {
                    if let Some(new) = name_field(ui, text, "") {
                        self.panels.naming = None;
                        if !new.is_empty() && new != name {
                            let change = cmd::rename(self.editor.scene(), &id, &new);
                            self.apply(change);
                        }
                    }
                } else {
                    let title = egui::Label::new(egui::RichText::new(&name).font(theme::bold(14.0)).color(theme::STRONG)).truncate().sense(Sense::click());
                    if ui.add(title).on_hover_text("Double-click to rename").double_clicked() {
                        self.panels.naming = Some((id.clone(), name.clone()));
                    }
                }
                if !sort.eq_ignore_ascii_case(&name) {
                    ui.weak(sort);
                }
                if !about.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(about).color(theme::WEAK).size(11.5)).wrap());
                }
                ui.add_space(8.0);
                let any = effect.is_some_and(|effect| self.with_controls(1.0, 1.0, |controls, picker, cx, out: &mut Out| controls.settings(ui, picker, cx, &effect, out)));
                if !any {
                    ui.weak(if kind_is_here(&scene, &target) { "Nothing to set here" } else { "It doesn't show on this frame" });
                }
            });
        });
    }

    /// Layers from left to right, and frames from top to bottom.
    pub fn x_sheet(&mut self, ui: &mut Ui) {
        let scene = self.editor.scene().clone();
        let layers: Vec<Id> = timeline::layers(&scene).into_iter().cloned().collect();
        if layers.is_empty() {
            return empty(ui, "There are no layers yet");
        }
        let (now, length) = (self.player.frame(), scene.info.length);
        let whole = ui.available_rect_before_wrap();
        let top = 24.0;
        let body = Rect::from_min_max(whole.min + vec2(GUTTER, top), whole.max);
        if body.width() < 20.0 || body.height() < CELL.y {
            return;
        }
        // Follows the current frame, like the timeline.
        let (before, saved) = self.panels.sheet.map_or((None, 0.0), |(frame, y)| (Some(frame), y));
        let mut area = egui::ScrollArea::both().id_salt("x-sheet").auto_shrink(false);
        let at = now as f32 * CELL.y;
        if before != Some(now) && (at < saved || at + CELL.y > saved + body.height() - 12.0) {
            area = area.vertical_scroll_offset((at - body.height() / 3.0).max(0.0));
        }
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("sheet"));
        let size = vec2(CELL.x * layers.len() as f32, CELL.y * length as f32);
        let mut seek = None;
        let output = area.show_viewport(&mut inner, |ui, view| {
            let (rect, response) = ui.allocate_exact_size(size.max(view.size()), Sense::click_and_drag());
            let painter = ui.painter().clone();
            let cell = |p: Pos2| {
                let (column, frame) = (((p.x - rect.left()) / CELL.x).floor(), ((p.y - rect.top()) / CELL.y).floor() as i32);
                (layers.get(column.max(0.0) as usize), frame.clamp(0, length - 1))
            };
            let frames = (view.top() / CELL.y) as i32..((view.bottom() / CELL.y).ceil() as i32).min(length);
            for frame in frames.clone() {
                let line = Rect::from_min_size(pos2(rect.left(), rect.top() + frame as f32 * CELL.y), vec2(rect.width(), CELL.y));
                if frame == now {
                    painter.rect_filled(line, 0.0, theme::ACCENT.gamma_multiply(0.18));
                }
                let strong = (frame + 1) % 12 == 0;
                painter.hline(line.x_range(), line.bottom(), Stroke::new(1.0, if strong { theme::EDGE } else { theme::BAR }));
            }
            for (i, layer) in layers.iter().enumerate() {
                let left = rect.left() + i as f32 * CELL.x;
                let column = Rect::from_min_size(pos2(left, rect.top()), vec2(CELL.x, size.y));
                painter.vline(column.right(), column.y_range(), Stroke::new(1.0, theme::BAR));
                if ui.clip_rect().intersects(column) {
                    self.sheet_column(ui, &scene, layer, column, frames.clone());
                }
            }
            if let Some(p) = response.interact_pointer_pos().filter(|_| response.dragged() || response.clicked()) {
                let (layer, frame) = cell(p);
                seek = Some((layer.cloned().filter(|_| response.clicked() || response.drag_started()), frame));
            }
            if response.secondary_clicked()
                && let Some(p) = response.interact_pointer_pos()
                && let (Some(layer), frame) = cell(p)
            {
                self.panels.cell = Some((layer.clone(), frame));
                seek = Some((Some(layer.clone()), frame));
            }
            response.context_menu(|ui| self.sheet_menu(ui, &scene));
        });
        if let Some((layer, frame)) = seek {
            self.player.pause();
            self.player.seek(frame);
            if let Some(layer) = layer {
                self.pick(Pick::Row(layer));
            }
        }
        // The names and the numbers stay while the rest scrolls.
        let offset = output.state.clamped_offset();
        self.panels.sheet = Some((now, offset.y));
        let painter = ui.painter_at(whole);
        let heads = Rect::from_min_max(pos2(body.left(), whole.top()), pos2(whole.right(), body.top()));
        painter.rect_filled(Rect::from_min_max(whole.min, pos2(whole.right(), body.top())), 0.0, theme::BAR);
        painter.rect_filled(Rect::from_min_max(whole.min, pos2(body.left(), whole.bottom())), 0.0, theme::BAR);
        for (i, layer) in layers.iter().enumerate() {
            let rect = Rect::from_min_size(pos2(body.left() + i as f32 * CELL.x - offset.x, heads.top()), vec2(CELL.x, top));
            let clip = ui.painter_at(rect.shrink2(vec2(4.0, 0.0)).intersect(heads));
            let chosen = self.selected.as_ref() == Some(layer);
            if chosen {
                ui.painter_at(heads).rect_filled(rect, 0.0, theme::RAISED);
            }
            clip.text(rect.center(), Align2::CENTER_CENTER, &scene.layers[layer].name, theme::bold(11.0), if chosen { theme::STRONG } else { theme::TEXT });
            let shown = rect.intersect(heads);
            if shown.is_positive() && ui.interact(shown, ui.scope_id().with(("sheet head", layer.as_str())), Sense::click()).clicked() {
                self.pick(Pick::Row(layer.clone()));
            }
        }
        let numbers = ui.painter_at(Rect::from_min_max(pos2(whole.left(), body.top()), pos2(body.left(), whole.bottom())));
        for frame in (offset.y / CELL.y) as i32..(((offset.y + body.height()) / CELL.y).ceil() as i32).min(length) {
            let middle = body.top() + (frame as f32 + 0.5) * CELL.y - offset.y;
            let color = if frame == now { theme::ACCENT } else if frame % 2 == 0 { theme::TEXT } else { theme::WEAK };
            numbers.text(pos2(body.left() - 7.0, middle), Align2::RIGHT_CENTER, frame + 1, FontId::proportional(11.0), color);
        }
    }

    /// One layer of the X-sheet. A drawing has its name where it starts, and a
    /// line for as long as it stays.
    fn sheet_column(&self, ui: &Ui, scene: &Scene, layer: &Id, column: Rect, frames: std::ops::Range<i32>) {
        let painter = ui.painter();
        let shown = |frame: i32| -> Option<(String, bool)> {
            let active = scene.active_block(layer, frame)?;
            match scene.drawing_of(&active.block.places) {
                Some(_) => scene.cel_of(active.block, active.local, frame).and_then(|c| scene.cels.get(c)).map(|c| (c.name.clone(), true)),
                None => {
                    let node = scene.nodes.get(&active.block.places).map(|n| label(self.compiler.registry(), n));
                    node.or(scene.groups.get(&active.block.places).map(|g| g.name.clone())).map(|n| (n, false))
                }
            }
        };
        let start = |frame: i32| scene.active_block(layer, frame).map(|a| a.block_id.clone());
        let mut before = shown(frames.start - 1).map(|s| (s, start(frames.start - 1)));
        for frame in frames.clone() {
            let now = shown(frame).map(|s| (s, start(frame)));
            let rect = Rect::from_min_size(pos2(column.left(), column.top() + frame as f32 * CELL.y), CELL);
            let clip = painter.with_clip_rect(rect.intersect(ui.clip_rect()));
            if let Some(((name, drawn), _)) = &now {
                let color = if *drawn { theme::DRAWING } else { theme::EFFECT };
                clip.rect_filled(rect.shrink2(vec2(1.0, 0.0)), 0.0, color.gamma_multiply(0.16));
                // The first one in view says what it is, too.
                if now != before || frame == frames.start {
                    clip.text(rect.center(), Align2::CENTER_CENTER, name, FontId::proportional(11.0), if now != before { theme::STRONG } else { theme::WEAK });
                    if now != before {
                        clip.hline(rect.x_range(), rect.top(), Stroke::new(1.0, color));
                    }
                } else {
                    clip.vline(rect.center().x, rect.y_range(), Stroke::new(1.0, color));
                }
            }
            before = now;
        }
    }

    fn sheet_menu(&mut self, ui: &mut Ui, scene: &Scene) {
        let Some((layer, frame)) = self.panels.cell.clone() else { return };
        ui.set_min_width(180.0);
        let cels = drawings(scene, &layer, frame);
        ui.add_enabled_ui(!cels.is_empty(), |ui| {
            ui.menu_button("Show drawing", |ui| {
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    let now = scene.cel_at(&layer, frame);
                    for cel in &cels {
                        if ui.add(egui::Button::selectable(now == Some(cel), &scene.cels[cel].name)).clicked() {
                            let change = cmd::expose_cel(scene, &layer, frame, cel);
                            self.apply(change);
                            ui.close();
                        }
                    }
                });
            });
        });
        if ui.button("New drawing").clicked() {
            self.new_drawing();
        }
        if ui.add_enabled(!cels.is_empty(), egui::Button::new("Duplicate drawing")).clicked() {
            self.duplicate_drawing(&layer, frame);
        }
        if ui.add_enabled(!cels.is_empty(), egui::Button::new("Remove drawing")).on_hover_text("The one before it holds instead").clicked() {
            let change = cmd::remove_cel(scene, &layer, frame);
            self.apply(change);
        }
    }

    fn duplicate_drawing(&mut self, layer: &Id, frame: i32) {
        let change = cmd::duplicate_cel(self.editor.scene(), layer, frame).map(|c| c.0);
        self.player.pause();
        self.apply(change);
    }

    pub fn drawings(&mut self, ui: &mut Ui) {
        let (scene, frame) = (self.editor.scene().clone(), self.frame());
        let Some(layer) = self.selected.clone().filter(|l| scene.layers.contains_key(l)) else { return empty(ui, "Select a layer to see its drawings") };
        margin(ui, |ui| {
            let cels = drawings(&scene, &layer, frame);
            ui.horizontal(|ui| {
                if ui.button("New").on_hover_text("Start a new drawing on this frame (N)").clicked() {
                    self.new_drawing();
                }
                let copy = ui.add_enabled(!cels.is_empty(), egui::Button::new("Duplicate"));
                if copy.on_hover_text("Start a copy of the drawing that shows, on this frame").clicked() {
                    self.duplicate_drawing(&layer, frame);
                }
                ui.add(egui::Label::new(egui::RichText::new(&scene.layers[&layer].name).weak()).truncate());
            });
            ui.add_space(6.0);
            if cels.is_empty() {
                return empty(ui, "This layer has no drawing on this frame");
            }
            let page = self.project.resolution;
            let room = ui.available_width() - 10.0;
            let columns = (room / 110.0).floor().max(1.0);
            let width = (room - 6.0 * (columns - 1.0)) / columns;
            let size = vec2(width, thumbs::height(width, page) + 20.0);
            let (now, mut left) = (scene.cel_at(&layer, frame).cloned(), DRAWN);
            let part = self.thumbs.part(cels.iter().map(|id| &scene.cels[id]), page);
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for row in cels.chunks(columns as usize) {
                    ui.horizontal(|ui| {
                        for id in row {
                            let (rect, card) = ui.allocate_exact_size(size, Sense::click());
                            let cel = &scene.cels[id];
                            card.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, now.as_ref() == Some(id), &cel.name));
                            if ui.is_rect_visible(rect) {
                                self.card(ui, rect, &card, cel, now.as_ref() == Some(id), part, &mut left);
                            }
                            self.card_actions(ui, rect, card, &scene, &layer, id, frame);
                        }
                    });
                }
            });
        });
    }

    #[expect(clippy::too_many_arguments)]
    fn card(&mut self, ui: &Ui, rect: Rect, card: &Response, cel: &std::sync::Arc<Cel>, now: bool, part: [f32; 4], left: &mut usize) {
        let picture = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - 20.0));
        ui.painter().rect_filled(rect, 6.0, if card.hovered() { theme::RAISED } else { theme::BAR });
        ui.painter().rect_filled(picture.shrink(3.0), 4.0, Color32::from_gray(236));
        let swatches = self.compiler.swatches(&self.project.color_models);
        // One that is still being read shows once it is there.
        let file = cel.art.as_ref().and_then(|a| a.all().find_map(|a| a.picture.as_deref()));
        let image = file.and_then(|file| match self.library.picture(&Want::File(file)) {
            Found::Ready(image) => Some(image),
            Found::Waiting(image) => image,
            Found::Missing(_) => Some(not_found().clone()),
        });
        if let Some(texture) = self.thumbs.get(ui.ctx(), cel, image, part, &swatches, left) {
            ui.painter().image(texture.id(), picture.shrink(3.0), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
        let name = ui.painter_at(rect);
        name.text(pos2(rect.center().x, rect.bottom() - 10.0), Align2::CENTER_CENTER, &cel.name, FontId::proportional(11.0), if now { theme::STRONG } else { theme::TEXT });
        if now {
            ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn card_actions(&mut self, ui: &mut Ui, rect: Rect, card: Response, scene: &Scene, layer: &Id, id: &Id, frame: i32) {
        if let Some((_, text)) = self.panels.renaming.as_mut().filter(|r| r.0 == *id) {
            let place = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 20.0), rect.max);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt(("name", id.as_str())));
            if let Some(new) = name_field(&mut inner, text, "") {
                self.panels.renaming = None;
                if !new.is_empty() && new != scene.cels[id].name {
                    let change = cmd::rename_cel(self.editor.scene(), id, &new);
                    self.apply(change);
                }
            }
            return;
        }
        if card.clicked() {
            self.player.pause();
            let change = cmd::expose_cel(scene, layer, frame, id);
            if change.as_ref().is_err() || change.as_ref().is_ok_and(|t| !t.edits.is_empty()) {
                self.apply(change);
            }
        }
        card.context_menu(|ui| {
            if ui.button("Go to where it shows").clicked() {
                match (0..scene.info.length).find(|f| scene.cel_at(layer, *f) == Some(id)) {
                    Some(frame) => self.player.seek(frame),
                    None => self.say("This drawing isn't on the timeline. Click it to show it on this frame"),
                }
            }
            if ui.button("Rename").clicked() {
                self.panels.renaming = Some((id.clone(), scene.cels[id].name.clone()));
            }
        });
        card.on_hover_text("Click to show this drawing from this frame on");
    }

    pub fn notes(&mut self, ui: &mut Ui) {
        let mut notes = self.editor.scene().info.notes();
        let before = notes.clone();
        if let Some(frame) = self.panels.draft {
            notes.insert(notes.partition_point(|n| n.frame <= frame), Note { frame, text: String::new(), done: false });
        }
        let (now, mut remove, mut seek) = (self.player.frame(), None, None);
        margin(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button(format!("Add note to frame {}", now + 1)).clicked() {
                    self.panels.draft = Some(now);
                    self.panels.note = Some((before.partition_point(|n| n.frame <= now), String::new()));
                }
                let open = notes.iter().filter(|n| !n.done && !n.text.is_empty()).count();
                if open > 0 {
                    ui.weak(format!("{open} to do"));
                }
            });
            ui.add_space(6.0);
            if notes.is_empty() {
                return empty(ui, "Notes say what still has to be done.\nThey have a mark on the timeline.");
            }
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for (i, note) in notes.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut note.done, "").on_hover_text("Done");
                        if ui.add(egui::Button::selectable(note.frame == now, format!("{}", note.frame + 1)).min_size(vec2(34.0, 0.0))).on_hover_text("Go to this frame").clicked() {
                            seek = Some(note.frame);
                        }
                        if ui.add(egui::Button::new("x").frame(false)).on_hover_text("Delete").clicked() {
                            remove = Some(i);
                        }
                        // Only what is finished becomes a step to undo.
                        let editing = self.panels.note.as_ref().is_some_and(|n| n.0 == i);
                        let mut text = if editing { self.panels.note.take().map(|n| n.1).unwrap_or_default() } else { note.text.clone() };
                        let color = if note.done { theme::WEAK } else { theme::TEXT };
                        let field = egui::TextEdit::multiline(&mut text).id_salt(("note", i)).desired_rows(1).desired_width(f32::INFINITY).text_color(color).hint_text("What to do");
                        let edit = ui.add(field);
                        if editing && note.text.is_empty() && text.is_empty() && !edit.has_focus() && !edit.lost_focus() {
                            edit.request_focus();
                        }
                        if edit.lost_focus() {
                            if note.text.is_empty() {
                                self.panels.draft = None;
                            }
                            note.text = text;
                        } else if edit.has_focus() || editing {
                            self.panels.note = Some((i, text));
                        }
                    });
                }
            });
        });
        if let Some(i) = remove {
            notes.remove(i);
            (self.panels.note, self.panels.draft) = (None, None);
        }
        notes.retain(|n| !n.text.trim().is_empty());
        if notes != before {
            let change = cmd::set_notes(self.editor.scene(), notes);
            self.apply(Ok::<_, String>(change));
        }
        if let Some(frame) = seek {
            self.player.pause();
            self.player.seek(frame);
        }
    }

    pub fn history(&mut self, ui: &mut Ui) {
        let (undo, redo) = self.editor.history();
        let (done, steps) = (undo.len(), undo.len() + redo.len());
        let labels: Vec<String> = undo.into_iter().chain(redo).map(String::from).collect();
        let mut to = None;
        margin(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).stick_to_bottom(done == steps).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for i in 0..=steps {
                    let name = i.checked_sub(1).map_or("As it was opened", |i| &labels[i]);
                    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 23.0), Sense::click());
                    row.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == done, name));
                    theme::paint_row(ui, rect, &row, i == done);
                    let color = match i.cmp(&done) {
                        std::cmp::Ordering::Less => theme::TEXT,
                        std::cmp::Ordering::Equal => theme::STRONG,
                        std::cmp::Ordering::Greater => theme::WEAK.gamma_multiply(0.7),
                    };
                    if i == done {
                        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 1.0, theme::ACCENT);
                    }
                    ui.painter_at(rect).text(pos2(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, name, FontId::proportional(12.0), color);
                    if row.on_hover_text("Go back or forward to here").clicked() {
                        to = Some(i);
                    }
                }
            });
        });
        if let Some(to) = to {
            for _ in to..done {
                self.undo(false);
            }
            for _ in done..to {
                self.undo(true);
            }
        }
    }
}

/// Whether a node shows, or it is a row.
fn kind_is_here(scene: &Scene, target: &Target) -> bool {
    scene.layers.contains_key(&target.id) || scene.groups.contains_key(&target.id) || scene.nodes.contains_key(&target.id)
}

/// The drawings that a layer can show on a frame.
fn drawings(scene: &Scene, layer: &Id, frame: i32) -> Vec<Id> {
    let drawing = scene.active_block(layer, frame).and_then(|a| scene.drawing_of(&a.block.places)).and_then(|d| scene.drawings.get(d));
    drawing.into_iter().flat_map(|d| &d.cels).filter(|c| scene.cels.contains_key(*c)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Event, Modifiers, PointerButton, RawInput};
    use studio_model::Preset;

    struct Test {
        open: Open,
        ctx: Context,
        time: f64,
        dir: std::path::PathBuf,
    }

    impl Test {
        fn new() -> Test {
            let dir = std::env::temp_dir().join(format!("studio-panels-{}", Id::new("t")));
            std::fs::create_dir(&dir).unwrap();
            let ctx = Context::default();
            theme::install(&ctx);
            Test { open: Open::empty(&dir), ctx, time: 0.0, dir }
        }
        /// Draws a panel. Returns every text that shows, with its place.
        fn draw(&mut self, events: Vec<Event>, panel: impl Fn(&mut Open, &mut Ui)) -> Vec<(String, Rect)> {
            self.time += 0.1;
            let screen = Some(Rect::from_min_size(Pos2::ZERO, vec2(420.0, 600.0)));
            let input = RawInput { events, time: Some(self.time), screen_rect: screen, ..RawInput::default() };
            let mut out = self.ctx.run_ui(input, |ui| {
                panel(&mut self.open, ui);
                self.open.preset_windows(ui);
            });
            out.textures_delta.clear();
            fn texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                    egui::Shape::Vec(all) => all.iter().for_each(|s| texts(s, out)),
                    _ => {}
                }
            }
            let mut all = vec![];
            out.shapes.iter().for_each(|s| texts(&s.shape, &mut all));
            all
        }
        fn click(&mut self, text: &str, button: PointerButton, panel: impl Fn(&mut Open, &mut Ui) + Copy) {
            self.draw(vec![], panel);
            let all = self.draw(vec![], panel);
            let found = all.iter().find(|t| t.0 == text).unwrap_or_else(|| panic!("\"{text}\" isn't in {:?}", all.iter().map(|t| &t.0).collect::<Vec<_>>()));
            let pos = found.1.center();
            let press = |pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
            self.draw(vec![Event::PointerMoved(pos)], panel);
            self.draw(vec![press(true)], panel);
            self.draw(vec![press(false)], panel);
            self.draw(vec![], panel);
        }
        fn write(&mut self, text: &str, panel: impl Fn(&mut Open, &mut Ui) + Copy) {
            self.draw(vec![], panel);
            let key = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
            self.draw(vec![key(Key::A, Modifiers::COMMAND), Event::Text(text.into())], panel);
            self.draw(vec![key(Key::Enter, Modifiers::NONE)], panel);
            self.draw(vec![], panel);
        }
    }
    impl Drop for Test {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const LEFT: PointerButton = PointerButton::Primary;
    const RIGHT: PointerButton = PointerButton::Secondary;

    #[test]
    fn presets_are_saved_renamed_put_into_folders_updated_and_deleted() {
        let mut t = Test::new();
        let panel = |open: &mut Open, ui: &mut Ui| open.groups_panel(ui);
        let own = |t: &Test| {
            let all = &t.open.editor.scene().presets;
            all.iter().map(|(id, p)| (id.clone(), p.folder.clone(), p.name.clone(), p.nodes.len())).collect::<Vec<_>>()
        };
        t.click("Save selected as preset...", LEFT, panel);
        t.write("Hero", panel);
        let all = own(&t);
        assert_eq!((all.len(), &*all[0].2, all[0].3), (1, "Hero", 3));
        t.click("Hero", RIGHT, panel);
        t.click("Rename", LEFT, panel);
        t.write("Villain", panel);
        assert_eq!(own(&t)[0].2, "Villain");
        // A taken name is refused.
        t.click("Villain", RIGHT, panel);
        t.click("Rename", LEFT, panel);
        t.write("Drawing", panel);
        assert!(own(&t)[0].2 == "Villain" && t.open.hint.is_some());
        let id = own(&t)[0].0.clone();
        t.open.move_preset(&id, "People");
        assert_eq!(own(&t)[0].1, "People");
        // An update keeps the name and the folder.
        let fill = t.open.editor.scene().nodes.iter().find(|(_, n)| n.kind == "core.fill").unwrap().0.clone();
        let change = cmd::remove_items(t.open.editor.scene(), &[fill], false);
        assert!(t.open.apply(change));
        t.click("Villain", RIGHT, panel);
        t.click("Update from selected", LEFT, panel);
        assert_eq!((&*own(&t)[0].1, &*own(&t)[0].2, own(&t)[0].3), ("People", "Villain", 2));
        t.click("Villain", RIGHT, panel);
        t.click("Duplicate", LEFT, panel);
        assert_eq!(own(&t).len(), 2);
        // All of that is on disk, too.
        assert_eq!(studio_model::store::load_presets(&t.dir).value.len(), 2);
        t.click("Villain", RIGHT, panel);
        t.click("Delete...", LEFT, panel);
        assert_eq!(own(&t).len(), 2);
        t.click("Delete", LEFT, panel);
        assert_eq!(own(&t).iter().map(|p| &*p.2).collect::<Vec<_>>(), ["Villain 2"]);
        assert!(!own(&t).iter().any(|p| p.0 == Preset::drawing_id()));
    }

    #[test]
    fn drawings_are_used_again_from_their_list_and_the_x_sheet_says_where() {
        let mut t = Test::new();
        let panel = |open: &mut Open, ui: &mut Ui| open.drawings(ui);
        let layer = t.open.selected.clone().unwrap();
        let block = t.open.editor.scene().layers[&layer].blocks[0].clone();
        let change = cmd::resize_block(t.open.editor.scene(), &block, 30);
        assert!(t.open.apply(change));
        let first = t.open.editor.scene().cel_at(&layer, 0).unwrap().clone();
        let name = t.open.editor.scene().cels[&first].name.clone();
        t.open.player.seek(4);
        t.click("Duplicate", LEFT, panel);
        t.open.player.seek(8);
        t.click(&name, LEFT, panel);
        let shown = |t: &Test, frame| t.open.editor.scene().cel_at(&layer, frame) == Some(&first);
        assert_eq!([0, 3, 4, 7, 8, 20].map(|f| shown(&t, f)), [true, true, false, false, true, true]);
        // The name is where each drawing starts.
        let sheet = |open: &mut Open, ui: &mut Ui| open.x_sheet(ui);
        t.draw(vec![], sheet);
        let all = t.draw(vec![], sheet);
        assert_eq!(all.iter().filter(|x| x.0 == name).count(), 2);
        let steps = t.open.editor.history().0.len();
        let history = |open: &mut Open, ui: &mut Ui| open.history(ui);
        t.click("As it was opened", LEFT, history);
        assert_eq!(t.open.editor.history().1.len(), steps);
        t.click("Duplicate drawing", LEFT, history);
        assert_eq!([4, 8].map(|f| shown(&t, f)), [false, false]);
    }

    #[test]
    fn a_note_is_one_step_and_goes_away_without_text() {
        let mut t = Test::new();
        let panel = |open: &mut Open, ui: &mut Ui| open.notes(ui);
        t.open.player.seek(6);
        t.click("Add note to frame 7", LEFT, panel);
        t.draw(vec![], panel);
        t.draw(vec![Event::Text("Bigger eyes".into())], panel);
        t.draw(vec![Event::PointerMoved(pos2(200.0, 500.0))], panel);
        for pressed in [true, false] {
            t.draw(vec![Event::PointerButton { pos: pos2(200.0, 500.0), button: LEFT, pressed, modifiers: Modifiers::NONE }], panel);
        }
        t.draw(vec![], panel);
        assert_eq!(t.open.editor.scene().info.notes(), [Note { frame: 6, text: "Bigger eyes".into(), done: false }]);
        t.open.undo(false);
        assert!(t.open.editor.scene().info.notes().is_empty());
        assert!(t.open.editor.undo_label().is_none());
    }

    #[test]
    fn settings_are_changed_in_the_properties_and_nodes_come_from_the_library() {
        let mut t = Test::new();
        let node = studio_model::Node::new("core.transform");
        let (change, id) = cmd::add_graph_node(t.open.editor.scene(), &Id::root(), node, [0.0, 0.0]).unwrap();
        assert!(t.open.apply(Ok::<_, String>(change)));
        t.open.pick(Pick::Node(id, None));
        let texts = t.draw(vec![], |open, ui| open.properties(ui));
        assert!(texts.iter().any(|x| x.0 == "Moves, turns and scales") && texts.len() > 8, "{texts:?}");
        let library = |open: &mut Open, ui: &mut Ui| {
            let kinds = open.compiler.registry();
            drop(open.nodes.ui(ui, kinds));
        };
        let texts = t.draw(vec![], library);
        assert!(texts.iter().any(|x| x.0 == "DRAWING") && texts.iter().any(|x| x.0 == "Drawing Pegs"), "{texts:?}");
    }
}
