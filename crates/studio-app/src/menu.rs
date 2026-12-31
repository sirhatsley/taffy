//! The menu for the right mouse button over the picture. Beside it, on the left,
//! is a list of nodes to work on: the ones next to the selected node, and the
//! ones a level up.

use crate::fields;
use crate::graph::label;
use crate::search::{Entry, list};
use eframe::egui::{self, Key, Pos2, Rect, Ui, vec2};
use studio_compiler::{Registry, Role};
use studio_model::json::Value;
use studio_model::{Id, Node, Scene, commands as cmd};

/// Something to work on.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    /// A layer or a group.
    Row(Id),
    /// The strokes or fills of the drawing on a layer, by the type of the node.
    Part(Id, String),
    /// An effect. For one inside a drawing, also the layer that shows it.
    Node(Id, Option<Id>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Cut,
    Copy,
    Paste,
    Clear,
    NewDrawing,
    Fit,
    SavePreset,
    /// Puts a node after what is selected, which follows these pegs.
    Follow { kind: &'static str, pegs: Vec<(&'static str, Value)> },
    /// Puts one there that follows a path, which is drawn next.
    FollowPath,
    /// Puts one there that applies a transformation again and again: at every new
    /// drawing, or at marks.
    Step { marks: bool },
    /// Adds a type of node to every drawing on the selected layer, and uses it.
    AddPart(String),
}

pub enum Answer {
    Waiting,
    Closed,
    Pick(Pick),
    Do(Command),
}

/// What is selected.
#[derive(Clone, Copy)]
pub struct Selected<'a> {
    pub row: Option<&'a Id>,
    /// The type of the drawing node that tools use.
    pub part: &'a str,
    /// An effect that is selected instead.
    pub node: Option<&'a Id>,
}

/// The nodes that follow pegs: their type, their name, and their settings for
/// the pegs.
const FOLLOW: &[(&str, &str, &[(&str, &str)])] = &[
    (cmd::FOLLOW_PEG, "Follow a peg", &[("peg", "Which peg?")]),
    ("core.spring", "Follow a peg on a spring", &[("peg", "Which peg?")]),
    ("core.twoPoints", "Stretch between two pegs", &[("first", "The first peg?"), ("second", "The second peg?")]),
];

pub struct Menu {
    at: Pos2,
    text: String,
    fresh: bool,
    /// Choosing pegs for one of `FOLLOW`, and the ones chosen so far.
    pegs: Option<(usize, Vec<Value>)>,
}

/// The things in a list, with what picking one does.
pub type Nodes = Vec<(Entry, Pick)>;

/// Whether there is nothing to do with a node in the picture, such as with plain
/// numbers. What picks the drawings is worth a visit, and so is what has tools.
fn only_values(registry: &Registry, node: &Node) -> bool {
    let kind = registry.get(&node.kind, node.kind_version);
    kind.is_some_and(|t| t.role() == Role::Value && t.tools().is_empty()) && !crate::graph::times(registry, node)
}

/// The nodes beside what is selected, and the ones a level up. Composites are
/// left out, since there is nothing to do with them in the picture.
pub fn nodes(scene: &Scene, registry: &Registry, selected: Selected, frame: i32) -> Nodes {
    let mut out = vec![];
    let title = |group: &Id| if *group == Id::root() { scene.info.name.clone() } else { scene.groups[group].name.clone() };
    let mut level = |group: &Id| {
        let record = &scene.groups[group];
        for id in record.rows.iter().chain(&record.nodes) {
            let name = scene.layers.get(id).map(|l| &l.name).or(scene.groups.get(id).map(|g| &g.name));
            match (name, scene.nodes.get(id)) {
                (Some(name), _) => out.push((Entry { group: title(group), name: name.clone() }, Pick::Row(id.clone()))),
                (_, Some(node)) if !cmd::is_composite(scene, id) => {
                    if !only_values(registry, node) {
                        out.push((Entry { group: title(group), name: label(registry, node) }, Pick::Node(id.clone(), None)));
                    }
                }
                _ => {}
            }
        }
    };
    // Inside a drawing, or a group.
    let drawing = selected.row.filter(|r| scene.layers.contains_key(*r)).and_then(|layer| {
        let group = crate::graph::inside(scene, layer, frame)?;
        let free = selected.node.is_none_or(|n| scene.holds(group, n));
        free.then_some((layer, group))
    });
    let item = selected.node.or(selected.row);
    let home = match drawing {
        Some((layer, _)) => cmd::parent(scene, layer),
        None => item.and_then(|i| cmd::parent(scene, i)),
    };
    let home = home.unwrap_or(Id::root());
    level(&home);
    if drawing.is_none() && home != Id::root() {
        let up = cmd::parent(scene, &home).unwrap_or(Id::root());
        level(&up);
    }
    if let Some((layer, group)) = drawing {
        let inner = scene.nodes_in(group).into_iter().filter(|n| !cmd::is_composite(scene, n)).filter_map(|id| {
            let node = scene.nodes.get(id)?;
            let pick = if node.drawing.is_some() { Pick::Part(layer.clone(), node.part()) } else { Pick::Node(id.clone(), Some(layer.clone())) };
            (!only_values(registry, node)).then(|| (Entry { group: title(group), name: label(registry, node) }, pick))
        });
        let inner: Nodes = inner.collect();
        out.splice(0..0, inner);
    }
    out
}

/// Whether something in the list is what is selected now.
fn is_selected(pick: &Pick, selected: Selected) -> bool {
    match pick {
        Pick::Row(id) => selected.row == Some(id),
        Pick::Part(layer, kind) => selected.node.is_none() && selected.row == Some(layer) && selected.part == kind,
        Pick::Node(id, _) => selected.node == Some(id),
    }
}

impl Menu {
    pub fn new(at: Pos2) -> Menu {
        Menu { at, text: String::new(), fresh: true, pegs: None }
    }

    #[expect(clippy::too_many_arguments)]
    pub fn show(&mut self, ui: &Ui, scene: &Scene, registry: &Registry, selected: Selected, frame: i32, can_paste: bool, draws: bool) -> Answer {
        let mut answer = Answer::Waiting;
        let screen = ui.ctx().content_rect();
        let all = nodes(scene, registry, selected, frame);
        let entries: Vec<Entry> = all.iter().map(|n| n.0.clone()).collect();
        let marked = |i: usize| is_selected(&all[i].1, selected);
        let (picked, picker) = list(ui, "nodes", self.at, true, "Search nodes", &mut self.text, &mut self.fresh, &entries, marked);
        if let Some(i) = picked {
            answer = Answer::Pick(all[i].1.clone());
        }
        let menu = egui::Area::new(ui.scope_id().with("commands")).order(egui::Order::Foreground);
        let menu = menu.fixed_pos(self.at + vec2(3.0, 0.0)).constrain_to(screen).show(ui.ctx(), |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_width(190.0);
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    if let Some(command) = self.commands(ui, scene, registry, selected, can_paste, draws) {
                        answer = Answer::Do(command);
                    }
                });
            });
        });
        let outside = |p: Pos2| ![picker, menu.response.rect].iter().any(|r: &Rect| r.contains(p));
        let (escape, click) = ui.input(|i| {
            let pressed = i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten();
            (i.key_pressed(Key::Escape), pressed.is_some_and(outside))
        });
        if matches!(answer, Answer::Waiting) && (escape || click) { Answer::Closed } else { answer }
    }

    fn commands(&mut self, ui: &mut Ui, scene: &Scene, registry: &Registry, selected: Selected, can_paste: bool, draws: bool) -> Option<Command> {
        let button = |ui: &mut Ui, enabled: bool, name: &str, keys: &str| ui.add_enabled(enabled, egui::Button::new(name).shortcut_text(keys)).clicked();
        if let Some((which, chosen)) = &mut self.pegs {
            let (kind, name, settings) = FOLLOW[*which];
            let mut back = false;
            ui.horizontal(|ui| {
                back = ui.button("<").on_hover_text("Back").clicked();
                ui.strong(name);
            });
            ui.weak(settings[chosen.len()].1);
            let mut done = None;
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for (name, value) in fields::pegs(scene).into_iter().filter(|p| !chosen.contains(&p.1)) {
                    if ui.button(name).clicked() {
                        done = Some(value);
                    }
                }
            });
            if let Some(value) = done {
                chosen.push(value);
                if chosen.len() == settings.len() {
                    let pegs = settings.iter().map(|s| s.0).zip(chosen.iter().cloned()).collect();
                    return Some(Command::Follow { kind, pegs });
                }
            }
            if back {
                self.pegs = None;
            }
            return None;
        }
        let mut out = None;
        for (enabled, name, keys, command) in [
            (draws, "Cut", "Ctrl+X", Command::Cut),
            (draws, "Copy", "Ctrl+C", Command::Copy),
            (draws && can_paste, "Paste", "Ctrl+V", Command::Paste),
            (draws, "Clear", "", Command::Clear),
        ] {
            if button(ui, enabled, name, keys) {
                out = Some(command);
            }
        }
        ui.separator();
        let count = fields::pegs(scene).len();
        for (i, (_, name, settings)) in FOLLOW.iter().enumerate() {
            let enabled = count >= settings.len() && (selected.row.is_some() || selected.node.is_some());
            let hint = if count < settings.len() { "Place pegs with the Peg tool (P) of a drawing first" } else { "Moves what is selected along with a peg of any layer, starting from this frame" };
            let response = ui.add_enabled(enabled, egui::Button::new(format!("{name}...")));
            if response.on_hover_text(hint).on_disabled_hover_text(hint).clicked() {
                self.pegs = Some((i, vec![]));
            }
        }
        let path = ui.add_enabled(selected.row.is_some() || selected.node.is_some(), egui::Button::new("Follow a path"));
        if path.on_hover_text("Adds a Path Peg that what is selected follows from this frame on, and lets you draw its path").clicked() {
            out = Some(Command::FollowPath);
        }
        let drawn = selected.node.is_none() && selected.row.is_some_and(|r| cmd::gives_timing(scene, r));
        let any = selected.row.is_some() || selected.node.is_some();
        for (marks, enabled, name, hint) in [
            (false, drawn, "Move with each drawing", "Adds a Peg whose movement is applied once more at every new drawing on this layer, from this frame on"),
            (true, any, "Move at marks", "Adds a Peg whose movement is applied once more at every mark. You set the marks on the timeline"),
        ] {
            if ui.add_enabled(enabled, egui::Button::new(name)).on_hover_text(hint).on_disabled_hover_text("Select a layer with drawings first").clicked() {
                out = Some(Command::Step { marks });
            }
        }
        ui.separator();
        if button(ui, draws || selected.row.is_none_or(|r| scene.groups.contains_key(r)), "New drawing", "N") {
            out = Some(Command::NewDrawing);
        }
        for part in selected.row.into_iter().flat_map(|row| crate::timeline::parts(registry, scene, row)).filter(|p| !p.on) {
            let hint = format!("Adds a {} node to every drawing on this layer", part.name);
            if ui.button(format!("Add {} to this layer", part.name)).on_hover_text(hint).clicked() {
                out = Some(Command::AddPart(part.part));
            }
        }
        if button(ui, selected.row.is_some(), "Save as preset...", "") {
            out = Some(Command::SavePreset);
        }
        ui.separator();
        if button(ui, true, "Fit page", "F") {
            out = Some(Command::Fit);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::Editor;

    #[test]
    fn the_list_has_the_nodes_beside_the_selected_one_and_the_level_above() {
        let registry = Registry::builtin();
        let mut e = Editor::new(Scene::new("Shot", 48));
        let mut run = |f: &dyn Fn(&Scene) -> Result<(studio_model::Transaction, Id), cmd::Refused>| {
            let (t, id) = f(e.scene()).unwrap();
            e.apply(t).unwrap();
            (id, e.scene().clone())
        };
        let root = Id::root();
        let (body, _) = run(&|s| cmd::add_group(s, &root, "body"));
        run(&|s| cmd::add_drawing_layer(s, &root, "sky", 0));
        let (legs, _) = run(&|s| cmd::add_drawing_layer(s, &body, "legs", 0));
        let (_, _) = run(&|s| cmd::add_graph_node(s, &body, Node::new("core.math"), [0.0; 2]));
        let (fade, scene) = run(&|s| cmd::add_graph_node(s, &body, Node::new("core.opacity"), [0.0; 2]));
        let names = |row: Option<&Id>, node: Option<&Id>| -> Vec<String> {
            let all = nodes(&scene, &registry, Selected { row, part: "core.stroke", node }, 0);
            all.iter().map(|(e, _)| format!("{}: {}", e.group, e.name)).collect()
        };
        assert_eq!(names(Some(&legs), None), ["legs-1: Brush", "legs-1: Sketch", "legs-1: Fill", "legs-1: Drawing Pegs", "body: legs", "body: Opacity"]);
        assert_eq!(names(Some(&legs), Some(&fade)), ["body: legs", "body: Opacity", "Shot: sky", "Shot: body"]);
        assert_eq!(names(Some(&body), None), ["Shot: sky", "Shot: body"]);
        let all = nodes(&scene, &registry, Selected { row: Some(&legs), part: "core.stroke", node: None }, 0);
        assert_eq!(all[2].1, Pick::Part(legs.clone(), "core.fill".into()));
        let on = |i: usize| is_selected(&all[i].1, Selected { row: Some(&legs), part: "core.stroke", node: None });
        // The layer is also marked, one level up.
        assert_eq!([on(0), on(1), on(4)], [true, false, true]);
    }
}
