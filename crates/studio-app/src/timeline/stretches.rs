//! Settings whose keyframes are markers, such as that of Hold: each one lasts until
//! the next, which shows as a stretch. See `Setting::marked`.

use super::*;
use studio_compiler::Marks;
use studio_model::When;

/// The settings of a node with markers: the name, and what the values are called.
fn marked(look: Look, node: &Node) -> Vec<(&'static str, Marks, f32)> {
    let Some(kind) = look.registry.get(&node.kind, node.kind_version) else { return vec![] };
    let default = |s: &studio_compiler::Setting| if let studio_compiler::Input::Number { default, .. } = s.input { default } else { 0.0 };
    kind.settings().iter().filter_map(|s| Some((s.name, s.marked?, default(s)))).collect()
}

/// A setting from one frame to another, and whether a marker starts it.
#[derive(Debug, PartialEq)]
pub(super) struct Stretch {
    pub from: i32,
    pub until: i32,
    pub value: f32,
    pub marker: bool,
}

/// The stretches of a setting in a block, or in the whole scene.
pub(super) fn stretches(node: &Node, name: &str, default: f32, block: Option<&Block>, length: i32) -> Vec<Stretch> {
    // What it is before the first marker.
    let base = node.params.iter().find(|(key, _)| key == name).and_then(|(_, v)| v.as_float().ok()).unwrap_or(default);
    let (start, end) = block.map_or((0, length), |b| (b.start, b.end()));
    let round = block.and_then(Block::repeats).filter(|l| *l > 0);
    let keys = node.keys.get(name).map_or(&[][..], |k| k);
    let mut out: Vec<Stretch> = vec![];
    let mut at = start;
    while at < end && out.len() < 1000 {
        let until = round.map_or(end, |l| at.saturating_add(l).min(end));
        let mut add = |from: i32, value: f32, marker: bool| {
            if let Some(last) = out.last_mut().filter(|l| l.until > from) {
                last.until = from;
            }
            out.retain(|s| s.from < s.until);
            out.push(Stretch { from, until, value, marker });
        };
        add(at, base, false);
        for key in keys {
            let from = at.saturating_add(key.frame);
            if (at..until).contains(&from) {
                add(from, key.value, true);
            } else if from < at {
                // It counts from before the content starts.
                add(at, key.value, false);
            }
        }
        at = until;
    }
    out
}

impl Timeline {
    /// Shows the markers of a node on its row, or in its block. Returns whether it can
    /// have any.
    #[expect(clippy::too_many_arguments)]
    pub(super) fn paint_stretches(&self, painter: &Painter, area: Rect, rect: Rect, look: Look, node: &Id, block: Option<&Block>, shift: i32) -> bool {
        let Some(node) = look.scene.nodes.get(node) else { return false };
        let all = marked(look, node);
        for (name, marks, default) in &all {
            for s in stretches(node, name, *default, block, look.scene.info.length) {
                if !s.marker && s.value == *default {
                    continue;
                }
                let x = |frame: i32| self.x(frame.saturating_add(shift), area);
                let (left, right) = (x(s.from), x(s.until));
                let seen = painter.clip_rect().x_range();
                if right < seen.min || left > seen.max {
                    continue;
                }
                if s.value != *default {
                    painter.rect_filled(Rect::from_x_y_ranges(left..=right, rect.top() + 4.0..=rect.bottom() - 4.0), 2.0, RATE.gamma_multiply(0.22));
                }
                painter.vline(left + 0.75, rect.top() + 3.0..=rect.bottom() - 3.0, Stroke::new(1.5, RATE));
                // Where each step starts.
                let step = s.value.round().max(1.0);
                if marks.steps && step > 1.0 && step * self.width >= 4.0 {
                    let first = (((seen.min - left) / (step * self.width)).floor().max(0.0) as i32).max(1);
                    let ticks = (first..).map(|i| left + i as f32 * step * self.width).take_while(|x| *x < right.min(seen.max));
                    ticks.for_each(|x| { painter.vline(x, rect.bottom() - 8.0..=rect.bottom() - 4.0, Stroke::new(1.0, Color32::from_white_alpha(80))); });
                }
                // Past the marker itself.
                let from = left + if s.marker { self.width / 2.0 + 8.0 } else { 5.0 };
                let font = FontId::proportional(11.0);
                let texts = [marks.name(s.value), format!("{}", s.value.round())].map(|t| painter.layout_no_wrap(t, font.clone(), Color32::from_white_alpha(220)));
                if let Some(text) = texts.into_iter().find(|t| from + t.size().x + 3.0 < right) {
                    painter.galley(pos2(from, rect.center().y - text.size().y / 2.0), text, Color32::WHITE);
                }
            }
        }
        !all.is_empty()
    }
}

/// The part of the menu that sets and removes markers on a frame.
pub(super) fn marker_menu(ui: &mut Ui, look: Look, effect: Effect, frame: i32) -> Option<Result<Transaction, String>> {
    let scene = look.scene;
    let mut change = None;
    let numbers = look.registry.numbers(&effect);
    for (name, marks, _) in marked(look, effect.node) {
        let now = numbers.iter().find(|n| n.0 == name).map_or(0.0, |n| n.2);
        let here = effect.node.keys.get(name).and_then(|keys| studio_model::value_at(keys.iter().find(|k| k.frame == effect.frame).map(std::slice::from_ref)?, When::plain(0.0)));
        ui.weak(format!("From frame {}", frame + 1));
        for (value, text) in marks.names {
            if ui.add(egui::Button::selectable(here == Some(*value), *text)).clicked() {
                change = Some(cmd::add_keys(scene, effect.id, &[(name, *value)], effect.frame));
                ui.close();
            }
        }
        if marks.steps {
            ui.horizontal(|ui| {
                ui.label("Every");
                let mut step = now;
                let field = egui::DragValue::new(&mut step).range(1.0..=1000.0).speed(0.05).max_decimals(0).update_while_editing(false);
                if ui.add(field).changed() {
                    let one = Id::parse("marker").expect("a valid ID");
                    change = Some(cmd::add_keys(scene, effect.id, &[(name, step)], effect.frame).map(|t| t.merged(&one)));
                }
                ui.label("frames");
            });
        }
        if ui.add_enabled(here.is_some(), egui::Button::new("Remove this marker")).clicked() {
            change = Some(cmd::remove_keys(scene, &[(effect.id.clone(), effect.frame)], Some(name)));
            ui.close();
        }
        ui.separator();
    }
    change.map(|c| c.map_err(|e| e.to_string()))
}
