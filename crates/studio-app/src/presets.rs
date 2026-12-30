//! Saving and changing node group presets.
//!
//! A preset is changed in the graph view, in a small scene of its own.

use crate::app::Open;
use crate::graph::{self, Graph};
use crate::theme;
use eframe::egui::{self, Ui};
use std::sync::Arc;
use studio_model::{Editor, Id, Preset, Scene, commands as cmd, store};

#[derive(Default)]
pub struct Editing {
    /// Whether the list of presets shows.
    pub show: bool,
    /// A group or layer that is about to become a preset, and its name.
    naming: Option<(Id, String)>,
    /// A preset that is getting another name.
    renaming: Option<(Id, String)>,
    /// The preset that is being changed.
    open: Option<Change>,
}

struct Change {
    id: Id,
    name: String,
    drawing: bool,
    /// The row that the preset is in.
    row: Id,
    editor: Editor,
    graph: Graph,
}

impl Editing {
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

    /// Opens a preset in the graph view.
    pub fn change_preset(&mut self, id: &Id) {
        let Some((_, preset)) = self.all_presets().into_iter().find(|p| p.0 == *id) else { return };
        let mut scene = Scene::new(&format!("Preset: {}", preset.name), 48);
        scene.presets = Arc::new([(id.clone(), preset.clone())].into());
        let (change, row) = match cmd::add_preset(&scene, &Id::root(), id, &preset.name, 0) {
            Ok(added) => added,
            Err(e) => return self.say(e.to_string()),
        };
        let mut graph = Graph::new();
        (graph.page, graph.preset) = (self.project.resolution, true);
        let editor = Editor::new(scene.with(&change));
        graph.enter(editor.scene().placed_on(&row).first().copied().unwrap_or(&row));
        self.presets.open = Some(Change { id: id.clone(), name: preset.name.clone(), drawing: preset.is_drawing(), row, editor, graph });
        self.presets.show = false;
    }

    /// Saves the preset that is open, unless it can't be used any more.
    pub fn finish_preset(&mut self) {
        let Some(open) = &self.presets.open else { return };
        let preset = Preset::of(open.editor.scene(), &open.row, 0, &open.name);
        let Some(preset) = preset.filter(|p| p.is_drawing() == open.drawing) else {
            return self.say("A drawing needs a Stroke or a Fill node");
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
        if !self.presets.show {
            return;
        }
        let (mut show, mut change, mut remove, mut rename) = (true, None, None, None);
        egui::Window::new("Node presets").order(egui::Order::Foreground).open(&mut show).collapsible(false).resizable(false).default_width(340.0).pivot(egui::Align2::CENTER_CENTER).default_pos(ui.ctx().content_rect().center()).show(ui.ctx(), |ui| {
            ui.label("Groups of nodes to start from. Shift+A on the timeline or in the graph adds one. To make one, right-click a group or a drawing in the graph.");
            ui.add_space(6.0);
            egui::Grid::new("presets").num_columns(3).spacing([14.0, 6.0]).show(ui, |ui| {
                for (id, preset) in &all {
                    let usual = *id == Preset::drawing_id();
                    match &mut self.presets.renaming {
                        Some((renamed, text)) if renamed == id => {
                            let edit = ui.add(egui::TextEdit::singleline(text).desired_width(120.0));
                            if edit.lost_focus() {
                                rename = Some((id.clone(), text.trim().to_string()));
                            } else {
                                edit.request_focus();
                            }
                        }
                        _ => {
                            let name = ui.add(egui::Label::new(&preset.name).sense(egui::Sense::click()));
                            if !usual && name.on_hover_text("Double-click to rename").double_clicked() {
                                self.presets.renaming = Some((id.clone(), preset.name.clone()));
                            }
                        }
                    }
                    ui.weak(match (usual, preset.is_drawing()) {
                        (true, _) => "What new drawings are made of",
                        (_, true) => "Drawing",
                        _ => "Group",
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Change").on_hover_text("Open it in the graph").clicked() {
                            change = Some(id.clone());
                        }
                        let changed = self.editor.scene().presets.contains_key(id);
                        let (text, hint) = if usual { ("Reset", "Back to a stroke, a fill and a composite") } else { ("Delete", "What was made from it stays") };
                        if ui.add_enabled(changed, egui::Button::new(text)).on_hover_text(hint).clicked() {
                            remove = Some(id.clone());
                        }
                    });
                    ui.end_row();
                }
            });
        });
        self.presets.show = show;
        if let Some((id, name)) = rename {
            self.presets.renaming = None;
            let taken = all.iter().any(|(i, p)| *i != id && p.name.eq_ignore_ascii_case(&name));
            if let Some((_, preset)) = all.iter().find(|p| p.0 == id).filter(|p| !name.is_empty() && p.1.name != name) {
                if taken {
                    self.say("There is already a preset with that name");
                } else {
                    self.set_preset(&id, Some(Preset { name, ..Preset::clone(preset) }));
                }
            }
        }
        if let Some(id) = remove {
            self.set_preset(&id, None);
        }
        if let Some(id) = change {
            self.change_preset(&id);
        }
    }
}
