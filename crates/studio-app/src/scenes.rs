//! The scenes of a project. Only one shows. The others keep their changes and
//! their undo steps while the project is open.

use crate::app::Open;
use crate::graph::Graph;
use crate::timeline::Timeline;
use crate::theme;
use eframe::egui::{self, Ui};
use std::collections::BTreeMap;
use std::sync::Arc;
use studio_model::{Edit, Editor, Id, Scene, SceneInfo, Transaction, store};

/// A scene that was open before.
struct Parked {
    editor: Editor,
    /// As it is on disk, if it is there.
    saved: Option<Scene>,
    problems: Vec<String>,
    frame: i32,
    selected: Option<Id>,
}

#[derive(Default)]
pub struct Scenes {
    parked: BTreeMap<Id, Parked>,
    /// What the scenes that weren't open yet are called.
    names: BTreeMap<Id, String>,
    /// The scene that is getting another name.
    renaming: Option<String>,
    /// Whether to delete the open scene is being asked.
    deleting: bool,
}

enum Wish {
    Show(usize),
    New,
    Copy,
    Rename,
    Delete,
    Move(usize),
}

impl Scenes {
    /// Reads what the scenes are called.
    pub fn new(dir: &std::path::Path, ids: &[Id]) -> Scenes {
        let names = ids.iter().filter_map(|id| Some((id.clone(), store::scene_name(dir, id).ok()?)));
        Scenes { names: names.collect(), ..Scenes::default() }
    }

    fn name(&self, id: &Id) -> String {
        let parked = self.parked.get(id).map(|p| p.editor.scene().info.name.clone());
        parked.or_else(|| self.names.get(id).cloned()).unwrap_or("Scene that can't be read".into())
    }

    pub fn unsaved(&self) -> bool {
        self.parked.values().any(|p| p.saved.as_ref().is_none_or(|s| !p.editor.scene().is_same(s)))
    }
}

impl Open {
    fn scene_name(&self, id: &Id) -> String {
        let scene = self.editor.scene();
        if scene.info.id == *id { scene.info.name.clone() } else { self.scenes.name(id) }
    }

    /// Writes the scenes that have changes and don't show.
    pub fn save_parked(&mut self) -> Result<(), String> {
        for parked in self.scenes.parked.values_mut() {
            let scene = parked.editor.scene();
            if parked.saved.as_ref().is_none_or(|s| !scene.is_same(s)) {
                store::save_scene(&self.dir, scene, parked.saved.as_ref()).map_err(|e| format!("The scene \"{}\" could not be saved.\n{e}", scene.info.name))?;
                parked.saved = Some(scene.clone());
            }
        }
        Ok(())
    }

    /// Every scene in order, with the changes that aren't saved.
    pub fn every_scene(&self) -> Result<Vec<Scene>, String> {
        let load = |id: &Id| {
            if *id == self.editor.scene().info.id {
                return Ok(self.editor.scene().clone());
            }
            match self.scenes.parked.get(id) {
                Some(parked) => Ok(parked.editor.scene().clone()),
                None => store::load_scene(&self.dir, id).map(|s| s.value).map_err(|e| e.to_string()),
            }
        };
        self.project.scenes.iter().map(load).collect()
    }

    /// Shows a scene, and puts away the one that shows now.
    fn show(&mut self, id: Id, next: Parked) {
        self.player.pause();
        let scene = self.editor.scene();
        let (presets, catalog, colors) = (scene.presets.clone(), scene.catalog.clone(), scene.colors.clone());
        let old = Parked {
            editor: std::mem::replace(&mut self.editor, next.editor),
            saved: std::mem::replace(&mut self.saved, next.saved),
            problems: std::mem::replace(&mut self.problems, next.problems),
            frame: self.player.frame(),
            selected: self.selected.take(),
        };
        self.scenes.parked.insert(old.editor.scene().info.id.clone(), old);
        // They belong to the project, and may have changed since.
        self.editor.set_presets(presets);
        self.editor.set_catalog(catalog);
        self.editor.set_colors(colors);
        self.update_nodes();
        if let Some(saved) = &mut self.saved {
            (saved.presets, saved.catalog) = (self.editor.scene().presets.clone(), self.editor.scene().catalog.clone());
        }
        self.scene_index = self.project.scenes.iter().position(|s| *s == id).unwrap_or(0);
        let mut graph = Graph::new();
        (graph.page, graph.organize, graph.hide_inactive) = (self.project.resolution, self.graph.organize, self.graph.hide_inactive);
        self.graph = graph;
        self.compiler.set_bypassed(Default::default());
        let mut timeline = Timeline::new();
        (timeline.shows, timeline.onion) = (self.timeline.shows, self.timeline.onion.clone());
        self.timeline = timeline;
        self.controls = Default::default();
        self.selected = next.selected;
        self.changed();
        self.player.seek(next.frame);
        self.hint = None;
    }

    pub fn show_scene(&mut self, index: usize) {
        let Some(id) = self.project.scenes.get(index).filter(|_| index != self.scene_index).cloned() else { return };
        let next = match self.scenes.parked.remove(&id) {
            Some(parked) => parked,
            None => match store::load_scene(&self.dir, &id) {
                Ok(scene) => Parked {
                    editor: Editor::new(scene.value.clone().with_catalog(self.editor.scene().catalog.clone())),
                    saved: Some(scene.value),
                    problems: scene.problems.iter().map(|p| p.to_string()).collect(),
                    frame: 0,
                    selected: None,
                },
                Err(e) => return self.say(format!("This scene could not be opened. {e}")),
            },
        };
        self.show(id, next);
    }

    /// Adds a scene after the one that shows, and shows it.
    fn add_scene(&mut self, scene: Scene) {
        let id = scene.info.id.clone();
        self.project.scenes.insert(self.scene_index + 1, id.clone());
        self.show(id, Parked { editor: Editor::new(scene), saved: None, problems: vec![], frame: 0, selected: None });
    }

    fn free_scene_name(&self, base: &str) -> String {
        let used: Vec<String> = self.project.scenes.iter().map(|id| self.scene_name(id)).collect();
        (1..).map(|n| format!("{base} {n}")).find(|n| !used.contains(n)).unwrap_or_default()
    }

    pub fn new_scene(&mut self) {
        let scene = Scene::new(&self.free_scene_name("Scene"), crate::app::LENGTH);
        self.add_scene(scene);
    }

    pub fn copy_scene(&mut self) {
        let mut scene = self.editor.scene().clone();
        let name = self.free_scene_name(&format!("{} copy", scene.info.name));
        scene.info = Arc::new(SceneInfo { id: Id::new("sc"), name, ..SceneInfo::clone(&scene.info) });
        self.add_scene(scene);
    }

    pub fn rename_scene(&mut self, name: &str) {
        let info = SceneInfo { name: name.into(), ..SceneInfo::clone(&self.editor.scene().info) };
        self.apply(Ok::<_, String>(Transaction::new("Rename scene", vec![Edit::Info(Arc::new(info))])));
    }

    /// Takes the open scene out of the project. Its files stay.
    pub fn delete_scene(&mut self) {
        if self.project.scenes.len() < 2 {
            return self.say("A project needs at least one scene");
        }
        let gone = self.scene_index;
        let next = if gone + 1 < self.project.scenes.len() { gone + 1 } else { gone - 1 };
        self.show_scene(next);
        if self.scene_index != next {
            return;
        }
        let id = self.project.scenes.remove(gone);
        self.scenes.parked.remove(&id);
        self.scene_index -= usize::from(next > gone);
    }

    pub fn scene_menu(&mut self, ui: &mut Ui) {
        let title = format!("{}  ({} of {})", self.editor.scene().info.name, self.scene_index + 1, self.project.scenes.len());
        let mut wish = None;
        ui.menu_button(title, |ui| {
            ui.set_min_width(200.0);
            egui::ScrollArea::vertical().max_height(ui.ctx().content_rect().height() * 0.6).show(ui, |ui| {
                for (i, id) in self.project.scenes.iter().enumerate() {
                    let entry = egui::Button::selectable(i == self.scene_index, self.scene_name(id));
                    if ui.add(entry.min_size(egui::vec2(ui.available_width(), 0.0))).clicked() {
                        wish = Some(Wish::Show(i));
                    }
                }
            });
            ui.separator();
            let (at, count) = (self.scene_index, self.project.scenes.len());
            for (enabled, name, what) in [
                (true, "New scene", Wish::New),
                (true, "Duplicate", Wish::Copy),
                (true, "Rename...", Wish::Rename),
                (at > 0, "Move earlier", Wish::Move(at.saturating_sub(1))),
                (at + 1 < count, "Move later", Wish::Move(at + 1)),
                (count > 1, "Delete...", Wish::Delete),
            ] {
                if ui.add_enabled(enabled, egui::Button::new(name)).clicked() {
                    wish = Some(what);
                }
            }
        })
        .response
        .on_hover_text("The scenes of this project");
        match wish {
            None => {}
            Some(Wish::Show(i)) => self.show_scene(i),
            Some(Wish::New) => self.new_scene(),
            Some(Wish::Copy) => self.copy_scene(),
            Some(Wish::Rename) => self.scenes.renaming = Some(self.editor.scene().info.name.clone()),
            Some(Wish::Delete) => self.scenes.deleting = true,
            Some(Wish::Move(to)) => {
                self.project.scenes.swap(self.scene_index, to);
                self.scene_index = to;
            }
        }
    }

    pub fn scene_windows(&mut self, ui: &Ui) {
        if let Some(mut name) = self.scenes.renaming.take() {
            let answer = theme::modal(egui::Id::unique("rename scene")).show(ui.ctx(), |ui| {
                ui.set_width(280.0);
                ui.strong("Rename scene");
                ui.add_space(6.0);
                let edit = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY));
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if !enter && ui.memory(|m| m.focused().is_none()) {
                    edit.request_focus();
                }
                ui.add_space(8.0);
                let named = !name.trim().is_empty();
                ui.horizontal(|ui| (ui.add_enabled(named, egui::Button::new("Rename")).clicked() || enter && named, ui.button("Cancel").clicked())).inner
            });
            match answer.inner {
                (true, _) => self.rename_scene(name.trim()),
                (_, true) => {}
                _ if answer.should_close() => {}
                _ => self.scenes.renaming = Some(name),
            }
        }
        if self.scenes.deleting {
            let answer = theme::modal(egui::Id::unique("delete scene")).show(ui.ctx(), |ui| {
                ui.set_max_width(360.0);
                ui.label(format!("Delete \"{}\" from this project?", self.editor.scene().info.name));
                ui.weak("This can't be undone. What was saved of it stays in the project folder, under \"scenes\".");
                ui.add_space(8.0);
                ui.horizontal(|ui| (ui.button("Delete").clicked(), ui.button("Cancel").clicked())).inner
            });
            if answer.inner.0 {
                self.delete_scene();
            }
            self.scenes.deleting = !(answer.inner.0 || answer.inner.1 || answer.should_close());
        }
    }
}
