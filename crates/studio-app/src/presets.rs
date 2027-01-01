//! The Node Groups panel: presets to start from, and the groups of the scene.
//!
//! A preset is changed in the graph view, in a small scene of its own.

use crate::app::Open;
use crate::graph::{self, Graph, Item};
use crate::library::{carry, heading};
use crate::menu::Pick;
use crate::theme;
use eframe::egui::{self, Align2, FontId, Rect, Sense, Ui, pos2, vec2};
use std::collections::BTreeSet;
use std::sync::Arc;
use studio_model::{Editor, Id, Preset, Scene, commands as cmd, store};

#[derive(Default)]
pub struct Editing {
    /// A group or layer that is about to become a preset, and its name.
    naming: Option<(Id, String)>,
    /// Something in the panel that is getting another name: a preset, a group, or
    /// a folder with the preset that starts it.
    renaming: Option<(Rename, String)>,
    /// A preset that is about to be deleted.
    deleting: Option<Id>,
    /// Headings that are closed.
    closed: BTreeSet<String>,
    /// Whether the list of groups has every drawing as well.
    drawings: bool,
    /// The preset that is being changed.
    open: Option<Change>,
}

#[derive(Clone, PartialEq)]
enum Rename {
    Preset(Id),
    Group(Id),
    Folder(String),
    /// A folder that doesn't exist yet, for a preset.
    Into(Id),
}

/// What the user picked in the panel.
enum Wish {
    Add(Id),
    Change(Id),
    Update(Id),
    Copy(Id),
    Move(Id, String),
    /// Back to what the program comes with.
    Reset,
    Select(Id),
    Open(Id),
    Keep(Id),
    ForNew(Id),
    Ungroup(Id),
    Remove(Id),
}

/// Without a name, presets are under this heading.
const PRESETS: &str = "Presets";
const ROW: f32 = 25.0;

struct Change {
    id: Id,
    name: String,
    folder: String,
    drawing: bool,
    /// The row that the preset is in.
    row: Id,
    editor: Editor,
    graph: Graph,
}

impl Editing {
    /// Adds a node to the preset that is open. Returns whether one is.
    pub fn want(&mut self, item: Item) -> bool {
        self.open.as_mut().map(|open| open.graph.want(item)).is_some()
    }
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }
    /// Undoes or redoes a change to the preset. Returns whether one is open.
    pub fn undo(&mut self, redo: bool) -> bool {
        let Some(open) = &mut self.open else { return false };
        if redo { open.editor.redo() } else { open.editor.undo() };
        true
    }
}

impl Open {
    /// Every preset. The usual drawing is always there.
    fn all_presets(&self) -> Vec<(Id, Arc<Preset>)> {
        let own = &self.editor.scene().presets;
        let id = Preset::drawing_id();
        let drawing = own.get(&id).cloned().unwrap_or_else(|| Arc::new(Preset::drawing()));
        let rest = own.iter().filter(|(i, _)| **i != id).map(|(i, p)| (i.clone(), p.clone()));
        std::iter::once((id.clone(), drawing)).chain(rest).collect()
    }

    fn set_preset(&mut self, id: &Id, preset: Option<Preset>) -> bool {
        let done = match &preset {
            Some(preset) => store::save_preset(&self.dir, id, preset),
            None => store::remove_preset(&self.dir, id),
        };
        if let Err(e) = done {
            self.say(format!("The preset could not be saved. {e}"));
            return false;
        }
        let mut all = studio_model::Presets::clone(&self.editor.scene().presets);
        match preset {
            Some(preset) => drop(all.insert(id.clone(), Arc::new(preset))),
            None => drop(all.remove(id)),
        }
        self.editor.set_presets(Arc::new(all));
        true
    }

    /// Asks for a name, and then keeps a group or the drawing on a layer.
    pub fn name_preset(&mut self, item: &Id) {
        let scene = self.editor.scene();
        if Preset::of(scene, item, self.frame(), "").is_none() {
            return self.say("Select a group or a layer with drawings to make a preset of it");
        }
        let name = scene.layers.get(scene.layer_of(item).unwrap_or(item)).map(|l| &l.name).or(scene.groups.get(item).map(|g| &g.name));
        self.presets.naming = Some((item.clone(), name.cloned().unwrap_or_default()));
    }

    /// Keeps something under a name. The same name replaces what it had.
    pub fn keep_preset(&mut self, item: &Id, name: &str) {
        let scene = self.editor.scene();
        let Some(preset) = Preset::of(scene, item, self.frame(), name) else { return };
        let same = self.all_presets().into_iter().find(|(_, p)| p.name.eq_ignore_ascii_case(name)).map(|p| p.0);
        let id = same.unwrap_or_else(|| Id::new("preset"));
        let folder = self.editor.scene().presets.get(&id).map_or(String::new(), |p| p.folder.clone());
        let preset = Preset { folder, ..preset };
        if id == Preset::drawing_id() && !preset.is_drawing() {
            return self.say("The preset \"Drawing\" has to be a drawing. Choose another name");
        }
        let draws = preset.is_drawing();
        if !self.set_preset(&id, Some(preset)) {
            return;
        }
        // The next drawings on this layer are made the same way.
        let layer = self.editor.scene().layer_of(item).unwrap_or(item).clone();
        if draws && id != Preset::drawing_id() && self.editor.scene().layers.contains_key(&layer) {
            let change = cmd::set_preset(self.editor.scene(), &layer, Some(id));
            self.apply(change);
        }
        self.say(format!("Saved the preset \"{name}\". It is in the list of things to add"));
    }

    /// Makes a drawing what every new drawing in the project starts as.
    pub fn use_for_new(&mut self, item: &Id) {
        let id = Preset::drawing_id();
        let old = self.all_presets().into_iter().find(|p| p.0 == id).map(|p| p.1);
        let Some(new) = Preset::of(self.editor.scene(), item, self.frame(), old.as_ref().map_or("Drawing", |p| &p.name)) else {
            return self.say("Select a layer with a drawing first");
        };
        if !new.is_drawing() {
            return self.say("Only a drawing without layers in it can be what new drawings start as");
        }
        if self.set_preset(&id, Some(new)) {
            self.say("New drawings in this project start like this one from now on. Those that are there stay as they are");
        }
    }

    /// Opens a preset in the graph view.
    pub fn change_preset(&mut self, id: &Id) {
        let Some((_, preset)) = self.all_presets().into_iter().find(|p| p.0 == *id) else { return };
        let mut scene = Scene::new(&format!("Preset: {}", preset.name), 48);
        scene.presets = Arc::new([(id.clone(), preset.clone())].into());
        scene.catalog = self.editor.scene().catalog.clone();
        let (change, row) = match cmd::add_preset(&scene, &Id::root(), id, &preset.name, 0) {
            Ok(added) => added,
            Err(e) => return self.say(e.to_string()),
        };
        let mut graph = Graph::new();
        (graph.page, graph.preset) = (self.project.resolution, true);
        let editor = Editor::new(scene.with(&change));
        graph.enter(editor.scene().placed_on(&row).first().copied().unwrap_or(&row));
        self.presets.open = Some(Change { folder: preset.folder.clone(), id: id.clone(), name: preset.name.clone(), drawing: preset.is_drawing(), row, editor, graph });
    }

    /// Saves the preset that is open, unless it can't be used any more.
    pub fn finish_preset(&mut self) {
        let Some(open) = &self.presets.open else { return };
        let preset = Preset::of(open.editor.scene(), &open.row, 0, &open.name).map(|p| Preset { folder: open.folder.clone(), ..p });
        let Some(preset) = preset.filter(|p| p.is_drawing() == open.drawing) else {
            return self.say("A drawing needs a Brush or a Fill node");
        };
        let (id, name) = (open.id.clone(), open.name.clone());
        if self.set_preset(&id, Some(preset)) {
            self.presets.open = None;
            self.say(format!("Saved the preset \"{name}\". Drawings and groups that were made from it stay as they are"));
        }
    }

    /// Shows the preset that is being changed, instead of the scene.
    pub fn preset_graph(&mut self, ui: &mut Ui) {
        let Some(open) = &mut self.presets.open else { return };
        let (mut save, mut cancel, mut said) = (false, false, None);
        egui::Frame::NONE.fill(ui.visuals().selection.bg_fill.gamma_multiply(0.6)).inner_margin(6.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("Changing the preset \"{}\"", open.name));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    cancel = ui.button("Cancel").clicked();
                    save = ui.button("Save preset").clicked();
                });
            });
        });
        let scene = open.editor.scene().clone();
        let look = graph::Look {
            scene: &scene,
            registry: self.compiler.registry(),
            swatches: self.compiler.swatches(&self.project.color_models),
            frame: 0,
            layer: None,
            hint: self.hint.as_ref().map(|h| h.0.as_str()),
        };
        for action in open.graph.ui(ui, look, &mut self.picker) {
            match action {
                graph::Action::Change(change) => {
                    let done = change.and_then(|t| open.editor.apply(t).map_err(|e| e.to_string()));
                    said = done.err().or(said);
                }
                graph::Action::Say(text) => said = Some(text),
                graph::Action::Layer(_) | graph::Action::Node(_) | graph::Action::Bypass | graph::Action::SavePreset(_) => {}
            }
        }
        if let Some(text) = said {
            self.say(text);
        }
        if save {
            self.finish_preset();
        } else if cancel {
            self.presets.open = None;
        }
    }

    pub fn preset_windows(&mut self, ui: &Ui) {
        let all = self.all_presets();
        if let Some((item, mut name)) = self.presets.naming.take() {
            let answer = theme::modal(egui::Id::unique("name preset")).show(ui.ctx(), |ui| {
                ui.set_width(300.0);
                ui.strong("Save as preset");
                ui.add_space(6.0);
                let edit = ui.add(egui::TextEdit::singleline(&mut name).hint_text("Name").desired_width(f32::INFINITY));
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if !enter && ui.memory(|m| m.focused().is_none()) {
                    edit.request_focus();
                }
                let replaces = all.iter().any(|(_, p)| p.name.eq_ignore_ascii_case(name.trim()));
                if replaces {
                    ui.weak(if name.trim().eq_ignore_ascii_case("drawing") { "New drawings will be made like this one." } else { "This replaces the preset with that name." });
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let save = ui.add_enabled(!name.trim().is_empty(), egui::Button::new(if replaces { "Replace" } else { "Save" }));
                    (save.clicked() || enter && !name.trim().is_empty(), ui.button("Cancel").clicked())
                })
                .inner
            });
            match answer.inner {
                (true, _) => self.keep_preset(&item, name.trim()),
                (_, true) => {}
                _ if answer.should_close() => {}
                _ => self.presets.naming = Some((item, name)),
            }
        }
        if let Some(id) = self.presets.deleting.clone() {
            let name = all.iter().find(|p| p.0 == id).map_or("", |p| &p.1.name);
            let answer = theme::modal(egui::Id::unique("delete preset")).show(ui.ctx(), |ui| {
                ui.set_width(320.0);
                ui.strong(format!("Delete the preset \"{name}\"?"));
                ui.add_space(4.0);
                ui.label("What was made from it stays as it is. This can't be undone.");
                ui.add_space(8.0);
                ui.horizontal(|ui| (theme::main_button(ui, "Delete").clicked(), ui.button("Cancel").clicked())).inner
            });
            let (delete, cancel) = answer.inner;
            if delete {
                self.set_preset(&id, None);
            }
            if delete || cancel || answer.should_close() {
                self.presets.deleting = None;
            }
        }
    }

    pub fn groups_panel(&mut self, ui: &mut Ui) {
        let mut wishes = vec![];
        egui::Frame::NONE.inner_margin(8.0).show(ui, |ui| {
            let scene = self.editor.scene().clone();
            let selected = self.selected.clone().filter(|id| Preset::of(&scene, id, self.frame(), "").is_some());
            ui.horizontal_wrapped(|ui| {
                let add = ui.add_enabled(selected.is_some(), egui::Button::new("Save selected as preset..."));
                let add = add.on_hover_text("Keep the selected group or drawing, to start from it again").on_disabled_hover_text("Select a group or a layer with drawings first");
                if add.clicked() {
                    wishes.extend(selected.clone().map(Wish::Keep));
                }
                let drawing = selected.clone().filter(|id| Preset::of(&scene, id, self.frame(), "").is_some_and(|p| p.is_drawing()));
                let new = ui.add_enabled(drawing.is_some(), egui::Button::new("Use for new drawings"));
                let new = new.on_hover_text("Every new drawing in this project starts with the same nodes and settings as the selected one").on_disabled_hover_text("Select a layer with a drawing first");
                if new.clicked() {
                    wishes.extend(drawing.map(Wish::ForNew));
                }
            });
            ui.add_space(4.0);
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                self.preset_list(ui, selected.is_some(), &mut wishes);
                ui.add_space(8.0);
                self.group_list(ui, &scene, &mut wishes);
            });
        });
        for wish in wishes {
            self.do_wish(wish);
        }
    }

    fn preset_list(&mut self, ui: &mut Ui, selected: bool, wishes: &mut Vec<Wish>) {
        let all = self.all_presets();
        let mut folders: Vec<String> = all.iter().map(|p| p.1.folder.clone()).filter(|f| !f.is_empty()).collect();
        folders.sort_by_key(|f| f.to_lowercase());
        folders.dedup();
        for folder in std::iter::once(String::new()).chain(folders.iter().cloned()) {
            let title = if folder.is_empty() { PRESETS } else { &folder };
            let mut inside: Vec<_> = all.iter().filter(|p| p.1.folder == folder).collect();
            // The usual drawing stays first.
            inside.sort_by_key(|(id, p)| (*id != Preset::drawing_id(), p.name.to_lowercase()));
            if self.name_field(ui, &Rename::Folder(folder.clone())) {
                continue;
            }
            let open = !self.presets.closed.contains(title);
            let head = heading(ui, title, inside.len(), open);
            if head.clicked() && !self.presets.closed.remove(title) {
                self.presets.closed.insert(title.into());
            }
            if let Some(item) = head.dnd_hover_payload::<Item>()
                && matches!(&*item, Item::Preset(_))
            {
                ui.painter().rect_stroke(head.rect, 4.0, egui::Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
            }
            if let Some(Item::Preset(id)) = head.dnd_release_payload::<Item>().as_deref() {
                wishes.push(Wish::Move(id.clone(), folder.clone()));
            }
            if !folder.is_empty() {
                head.on_hover_text("Drop presets here to put them into this folder").context_menu(|ui| {
                    if ui.button("Rename folder").clicked() {
                        self.presets.renaming = Some((Rename::Folder(folder.clone()), folder.clone()));
                    }
                    if ui.button("Remove folder").on_hover_text("Its presets stay").clicked() {
                        wishes.extend(inside.iter().map(|p| Wish::Move(p.0.clone(), String::new())));
                    }
                });
            }
            for (id, preset) in inside.into_iter().filter(|_| open) {
                if self.name_field(ui, &Rename::Preset(id.clone())) {
                    continue;
                }
                let usual = *id == Preset::drawing_id();
                let kind = if usual { "New drawings" } else if preset.is_drawing() { "Drawing" } else { "Group" };
                let color = if preset.is_drawing() { theme::DRAWING } else { theme::GROUP };
                let (row, more) = entry(ui, id, &preset.name, kind, color, 0.0, false);
                carry(ui, &row, Item::Preset(id.clone()), &preset.name);
                if row.double_clicked() {
                    wishes.push(Wish::Add(id.clone()));
                }
                let menu = |ui: &mut Ui| {
                    ui.set_min_width(180.0);
                    let mut item = |on: bool, name: &str, hint: &str, wish: Wish| {
                        if ui.add_enabled(on, egui::Button::new(name)).on_hover_text(hint).clicked() {
                            wishes.push(wish);
                        }
                    };
                    item(true, "Add to scene", "A double click does this too", Wish::Add(id.clone()));
                    item(true, "Edit in graph", "Change what it is made of. What was made from it before stays as it is", Wish::Change(id.clone()));
                    item(selected, "Update from selected", "Replace it with the selected group or drawing", Wish::Update(id.clone()));
                    item(true, "Duplicate", "", Wish::Copy(id.clone()));
                    ui.separator();
                    if usual {
                        let changed = self.editor.scene().presets.contains_key(id);
                        if ui.add_enabled(changed, egui::Button::new("Reset")).on_hover_text("Back to the drawing that the program comes with").clicked() {
                            wishes.push(Wish::Reset);
                        }
                        return;
                    }
                    if ui.button("Rename").clicked() {
                        self.presets.renaming = Some((Rename::Preset(id.clone()), preset.name.clone()));
                    }
                    ui.menu_button("Move to folder", |ui| {
                        if ui.add_enabled(!folder.is_empty(), egui::Button::new("No folder")).clicked() {
                            wishes.push(Wish::Move(id.clone(), String::new()));
                        }
                        for other in folders.iter().filter(|f| **f != folder) {
                            if ui.button(other).clicked() {
                                wishes.push(Wish::Move(id.clone(), other.clone()));
                            }
                        }
                        if ui.button("New folder...").clicked() {
                            self.presets.renaming = Some((Rename::Into(id.clone()), String::new()));
                        }
                    });
                    if ui.button("Delete...").clicked() {
                        self.presets.deleting = Some(id.clone());
                    }
                };
                either_menu(&row, &more, menu);
                row.on_hover_text("Drag it into the graph or onto the timeline, or double-click to add it");
                self.name_field(ui, &Rename::Into(id.clone()));
            }
        }
    }

    /// The groups of the open scene, inside of each other.
    fn group_list(&mut self, ui: &mut Ui, scene: &Scene, wishes: &mut Vec<Wish>) {
        let mut all: Vec<(Id, usize, bool)> = vec![];
        let mut stack = vec![(Id::root(), 0)];
        while let Some((id, depth)) = stack.pop() {
            if depth > 60 {
                continue;
            }
            let inside = match scene.layers.get(&id) {
                Some(_) => scene.placed_on(&id),
                None => cmd::members(scene, &id),
            };
            let Some(group) = scene.groups.get(&id) else {
                stack.extend(inside.into_iter().rev().map(|i| (i.clone(), depth)));
                continue;
            };
            let drawing = group.nodes.iter().any(|n| scene.nodes.get(n).is_some_and(|n| n.drawing.is_some()));
            let deeper = if id == Id::root() || drawing && !self.presets.drawings { depth } else { depth + 1 };
            stack.extend(inside.into_iter().rev().map(|i| (i.clone(), deeper)));
            if id != Id::root() && (!drawing || self.presets.drawings) {
                all.push((id, depth, drawing));
            }
        }
        const TITLE: &str = "Groups in this scene";
        let open = !self.presets.closed.contains(TITLE);
        if heading(ui, TITLE, all.len(), open).clicked() && !self.presets.closed.remove(TITLE) {
            self.presets.closed.insert(TITLE.into());
        }
        if !open {
            return;
        }
        ui.checkbox(&mut self.presets.drawings, "With drawings").on_hover_text("List the group of every drawing as well");
        if all.is_empty() {
            ui.add_space(4.0);
            ui.weak("Select nodes in the graph and press Ctrl+G to group them.");
        }
        for (id, depth, drawing) in all {
            if self.name_field(ui, &Rename::Group(id.clone())) {
                continue;
            }
            let group = &scene.groups[&id];
            // A drawing is best known by its layer.
            let layer = scene.layer_of(&id);
            let name = layer.filter(|_| drawing).and_then(|l| scene.layers.get(l)).map_or(&group.name, |l| &l.name);
            let chosen = self.selected.as_ref().is_some_and(|s| *s == id || Some(s) == layer);
            let color = if drawing { theme::DRAWING } else { theme::GROUP };
            let (row, more) = entry(ui, &id, name, if drawing { "Drawing" } else { "Group" }, color, depth as f32 * 14.0, chosen);
            if row.double_clicked() {
                wishes.push(Wish::Open(id.clone()));
            } else if row.clicked() {
                wishes.push(Wish::Select(id.clone()));
            }
            either_menu(&row, &more, |ui: &mut Ui| {
                ui.set_min_width(180.0);
                if ui.button("Open in graph").on_hover_text("A double click does this too").clicked() {
                    wishes.push(Wish::Open(id.clone()));
                }
                if ui.button("Save as preset...").clicked() {
                    wishes.push(Wish::Keep(id.clone()));
                }
                if drawing {
                    return;
                }
                ui.separator();
                if ui.button("Rename").clicked() {
                    self.presets.renaming = Some((Rename::Group(id.clone()), group.name.clone()));
                }
                if ui.button("Ungroup").on_hover_text("What is inside stays").clicked() {
                    wishes.push(Wish::Ungroup(id.clone()));
                }
                if ui.button("Delete").on_hover_text("With everything inside").clicked() {
                    wishes.push(Wish::Remove(id.clone()));
                }
            });
            row.on_hover_text("Click to select it, double-click to open it in the graph");
        }
    }

    /// The field for a new name, if this is what gets one. Returns whether it is.
    fn name_field(&mut self, ui: &mut Ui, what: &Rename) -> bool {
        let Some((_, text)) = self.presets.renaming.as_mut().filter(|r| r.0 == *what) else { return false };
        let field = egui::TextEdit::singleline(text).hint_text(if matches!(what, Rename::Into(_)) { "Name of the folder" } else { "Name" });
        let edit = ui.add(field.desired_width(f32::INFINITY));
        if !edit.lost_focus() {
            if !edit.has_focus() {
                edit.request_focus();
            }
            return true;
        }
        let text = text.trim().to_string();
        self.presets.renaming = None;
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) || text.is_empty() {
            return true;
        }
        let all = self.all_presets();
        match what {
            Rename::Preset(id) => {
                if all.iter().any(|(i, p)| i != id && p.name.eq_ignore_ascii_case(&text)) {
                    self.say("There is already a preset with that name");
                } else if let Some((_, preset)) = all.iter().find(|p| p.0 == *id).filter(|p| p.1.name != text) {
                    self.set_preset(id, Some(Preset { name: text, ..Preset::clone(preset) }));
                }
            }
            Rename::Group(id) => {
                let change = cmd::rename(self.editor.scene(), id, &text);
                self.apply(change);
            }
            Rename::Folder(old) => {
                for (id, _) in all.iter().filter(|p| p.1.folder == *old) {
                    self.do_wish(Wish::Move(id.clone(), text.clone()));
                }
            }
            Rename::Into(id) => self.do_wish(Wish::Move(id.clone(), text)),
        }
        true
    }

    /// Puts a preset under another heading, which doesn't have to be there yet.
    pub fn move_preset(&mut self, id: &Id, folder: &str) {
        if *id == Preset::drawing_id() {
            return self.say("The preset for new drawings always comes first");
        }
        if let Some((_, old)) = self.all_presets().into_iter().find(|p| p.0 == *id).filter(|p| p.1.folder != folder) {
            self.set_preset(id, Some(Preset { folder: folder.into(), ..Preset::clone(&old) }));
        }
    }

    fn do_wish(&mut self, wish: Wish) {
        let find = |open: &Open, id: &Id| open.all_presets().into_iter().find(|p| p.0 == *id).map(|p| Preset::clone(&p.1));
        match wish {
            Wish::Add(id) => self.want(Item::Preset(id)),
            Wish::Change(id) => self.change_preset(&id),
            Wish::Update(id) => {
                let (Some(old), Some(item)) = (find(self, &id), self.selected.clone()) else { return };
                let Some(new) = Preset::of(self.editor.scene(), &item, self.frame(), &old.name) else { return };
                // Layers may rely on it to make drawings.
                if old.is_drawing() && !new.is_drawing() {
                    return self.say(format!("\"{}\" makes drawings, so it can only be updated from a drawing", old.name));
                }
                if self.set_preset(&id, Some(Preset { folder: old.folder, ..new })) {
                    self.say(format!("Updated the preset \"{}\"", old.name));
                }
            }
            Wish::Copy(id) => {
                let Some(old) = find(self, &id) else { return };
                let taken: Vec<String> = self.all_presets().iter().map(|p| p.1.name.to_lowercase()).collect();
                let name = (2..).map(|n| format!("{} {n}", old.name)).find(|n| !taken.contains(&n.to_lowercase())).expect("there is always another number");
                self.set_preset(&Id::new("preset"), Some(Preset { name, ..old }));
            }
            Wish::Move(id, folder) => self.move_preset(&id, &folder),
            Wish::Reset => drop(self.set_preset(&Preset::drawing_id(), None)),
            Wish::Select(id) => {
                let row = self.editor.scene().layer_of(&id).cloned().unwrap_or(id);
                self.pick(Pick::Row(row));
            }
            Wish::Open(id) => {
                self.do_wish(Wish::Select(id.clone()));
                self.graph.look_into(self.editor.scene(), &id);
                self.wants_graph = true;
            }
            Wish::Keep(id) => self.name_preset(&id),
            Wish::ForNew(id) => self.use_for_new(&id),
            Wish::Ungroup(id) => {
                let change = cmd::ungroup(self.editor.scene(), &id).map(|c| c.0);
                self.apply(change);
            }
            Wish::Remove(id) => {
                let change = cmd::remove_items(self.editor.scene(), &[id], false);
                self.apply(change);
            }
        }
    }
}

/// A row for a preset or a group. Returns it and the button for its menu.
fn entry(ui: &mut Ui, id: &Id, name: &str, kind: &str, color: egui::Color32, indent: f32, chosen: bool) -> (egui::Response, egui::Response) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let key = ui.scope_id().with(("entry", id.as_str()));
    let response = ui.interact(rect, key, Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, name));
    let place = Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(24.0, ROW));
    let more = ui.interact(place, key.with("more"), Sense::click());
    more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("More about {name}")));
    theme::paint_row(ui, rect, &response, chosen);
    let painter = ui.painter_at(rect);
    let left = rect.left() + 14.0 + indent;
    painter.circle_filled(pos2(left, rect.center().y), 3.5, color);
    let kind = painter.text(pos2(rect.right() - 30.0, rect.center().y), Align2::RIGHT_CENTER, kind, FontId::proportional(10.5), theme::WEAK);
    let mut job = egui::text::LayoutJob::simple_singleline(name.into(), FontId::proportional(12.5), theme::TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width((kind.left() - left - 20.0).max(1.0));
    let galley = painter.layout_job(job);
    painter.galley(pos2(left + 12.0, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT);
    for i in [-1.0, 0.0, 1.0] {
        painter.circle_filled(place.center() + vec2(i * 4.5, 0.0), 1.4, if more.hovered() { theme::STRONG } else { theme::WEAK });
    }
    (response, more)
}

/// The same menu for a right click on a row and for its button.
fn either_menu(row: &egui::Response, more: &egui::Response, menu: impl FnOnce(&mut Ui)) {
    let mut menu = Some(menu);
    let mut show = |ui: &mut Ui| {
        if let Some(menu) = menu.take() {
            menu(ui);
        }
    };
    row.context_menu(&mut show);
    egui::Popup::menu(more).show(&mut show);
}
