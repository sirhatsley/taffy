//! Widgets for settings that aren't plain numbers. The panel over the picture,
//! the graph and the tools all use these.

use crate::picker::Picker;
use eframe::egui::{self, Response, Ui, Vec2};
use studio_compiler::{Input, Setting, Swatches};
use studio_model::json::Value;
use studio_model::{Color, Id, Record, Scene, commands as cmd};

/// Every peg in the scene: what the user sees, and what is saved.
pub fn pegs(scene: &Scene) -> Vec<(String, Value)> {
    let layers = crate::timeline::layers(scene);
    let all = layers.into_iter().flat_map(|id| {
        let layer = &scene.layers[id].name;
        cmd::pegs_on(scene, id).into_iter().map(move |peg| (format!("{layer} / {peg}"), cmd::peg_reference(id, &peg)))
    });
    all.collect()
}

/// The pegs that a setting of a node can use. With a picture connected, those are
/// the ones in it.
fn pegs_for(scene: &Scene, node: Option<&Id>, setting: &Setting, seen_from: &str) -> (Vec<(String, Value)>, bool) {
    let all = pegs(scene);
    let Some(there) = node.and_then(|n| cmd::pegs_for(scene, n, setting.name, seen_from)) else { return (all, false) };
    let there = there.iter().filter_map(|(layer, peg)| all.iter().find(|a| a.1 == cmd::peg_reference(layer, peg)).cloned());
    (there.collect(), true)
}

/// Shows a choice, a switch, a color or a peg. `stored` is its value, if it has
/// one. Returns a new value to save.
#[expect(clippy::too_many_arguments)]
pub fn show(ui: &mut Ui, picker: &mut Picker, scene: &Scene, node: Option<&Id>, swatches: &Swatches, setting: &Setting, stored: Option<&Value>, key: egui::Id, size: Vec2) -> (Response, Option<Value>) {
    match setting.input {
        // These are shown where they are used, since they can be animated.
        Input::Number { .. } | Input::List => (ui.label(""), None),
        Input::Switch { default } => {
            let mut on = stored.and_then(|v| v.as_bool().ok()).unwrap_or(default);
            let response = ui.add_sized(size, egui::Checkbox::without_text(&mut on));
            let new = response.changed().then_some(Value::Bool(on));
            (response, new)
        }
        Input::Choice { options } => {
            let before = options.iter().position(|o| stored.is_some_and(|v| v.as_str() == Ok(*o))).unwrap_or(0);
            let mut now = before;
            let list = egui::ComboBox::from_id_salt(key).width(size.x).truncate().selected_text(options.get(before).copied().unwrap_or_default());
            let list = list.show_ui(ui, |ui| {
                for (i, option) in options.iter().enumerate() {
                    ui.selectable_value(&mut now, i, *option);
                }
            });
            (list.response, (now != before).then(|| Value::text(options[now])))
        }
        Input::Color { default } => {
            let color = stored.and_then(|v| Color::read(v.clone()).ok()).unwrap_or_else(|| studio_compiler::pickers::wheel(default));
            let (response, new) = picker.button(ui, key, setting.label, &color, swatches, size);
            (response, new.map(|c| c.write()))
        }
        Input::Sound => {
            let layers = crate::timeline::layers(scene);
            let all: Vec<(&str, &Id)> = layers.iter().map(|id| (&*scene.layers[*id].name, *id)).filter(|(_, id)| !scene.layers[*id].sounds.is_empty()).collect();
            let stored = stored.and_then(|v| v.as_id().ok());
            let before = all.iter().position(|(_, id)| Some(*id) == stored.as_ref());
            let mut now = before;
            let text = before.map_or(if stored.is_some() { "(missing)" } else { "Choose..." }, |i| all[i].0);
            let list = egui::ComboBox::from_id_salt(key).width(size.x).truncate().selected_text(text).show_ui(ui, |ui| {
                for (i, (name, _)) in all.iter().enumerate() {
                    ui.selectable_value(&mut now, Some(i), *name);
                }
                if all.is_empty() {
                    ui.weak("No layer has a sound yet. Import one with a right-click on the timeline");
                }
            });
            (list.response, now.filter(|_| now != before).map(|i| Value::id(all[i].1)))
        }
        Input::Peg { seen_from } => {
            let (all, there) = pegs_for(scene, node, setting, seen_from);
            // Of the pegs in a picture, the first one counts until one is chosen.
            let first = || (there && stored.is_none() && !all.is_empty()).then_some(0);
            let before = all.iter().position(|(_, v)| Some(v) == stored).or_else(first);
            let mut now = before;
            let lost = stored.and_then(cmd::read_peg_reference).map(|(_, peg)| format!("{peg} (missing)"));
            let text = before.map(|i| all[i].0.clone()).or(lost).unwrap_or("Choose...".into());
            let list = egui::ComboBox::from_id_salt(key).width(size.x).truncate().selected_text(text).show_ui(ui, |ui| {
                for (i, (name, _)) in all.iter().enumerate() {
                    ui.selectable_value(&mut now, Some(i), name);
                }
                if all.is_empty() && there {
                    ui.weak("The picture that is connected here has no pegs");
                } else if all.is_empty() {
                    ui.weak("There are no pegs yet. Place one with the Peg tool (P) of a drawing");
                }
            });
            (list.response, now.filter(|_| now != before).map(|i| all[i].1.clone()))
        }
    }
}
