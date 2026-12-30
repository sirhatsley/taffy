//! A small panel over the picture that says what the tools are for: the way to
//! the selected node, and the drawing that shows.

use crate::graph::label;
use eframe::egui::{Align2, Color32, FontId, Rect, Ui, vec2};
use studio_compiler::Registry;
use studio_model::{Id, Scene, commands as cmd};

pub struct Info {
    /// From the scene to the node.
    pub path: Vec<String>,
    /// The drawing, or an empty string for an effect.
    pub drawing: String,
    /// Whether that still has to be drawn.
    pub missing: bool,
    pub frame: String,
}

/// Finds out what to show. `node` is what the tools work on, and `layer` the
/// row that is selected.
pub fn info(scene: &Scene, registry: &Registry, layer: Option<&Id>, node: Option<&Id>, frame: i32) -> Info {
    let mut path = vec![];
    let name = |id: &Id| scene.layers.get(id).map(|l| l.name.clone()).or(scene.groups.get(id).map(|g| g.name.clone()));
    let mut home = |from: &Id| {
        let mut at = Some(scene.layer_of(from).unwrap_or(from).clone());
        let mut up = vec![];
        while let Some(id) = at.filter(|id| *id != Id::root() && up.len() < 100) {
            up.extend(name(&id));
            at = cmd::parent(scene, &id);
        }
        path.extend(up.into_iter().rev());
    };
    let in_layer = |node: &Id, layer: &Id| scene.active_block(layer, frame).and_then(|a| scene.groups.get(&a.block.places)).is_some_and(|g| g.nodes.contains(node));
    match (layer, node) {
        (Some(layer), Some(node)) if in_layer(node, layer) => home(layer),
        (_, Some(node)) => home(node),
        (Some(layer), None) => home(layer),
        _ => {}
    }
    if let Some(node) = node.and_then(|id| scene.nodes.get(id).or_else(|| scene.nodes.get(&scene.active_block(id, frame)?.block.places))) {
        path.push(label(registry, node));
    }
    path.insert(0, scene.info.name.clone());

    let (mut drawing, mut missing) = (String::new(), false);
    // An effect in the graph isn't part of the drawing that is selected with it.
    let layer = layer.filter(|l| node.is_none_or(|n| in_layer(n, l) || n == *l));
    if let Some(active) = layer.and_then(|l| scene.active_block(l, frame)).filter(|a| scene.drawing_of(&a.block.places).is_some()) {
        let cel = scene.cel_of(active.block, active.local, frame);
        drawing = match (cel.and_then(|c| scene.cels.get(c)), scene.timed_by(&active.block.places)) {
            (Some(cel), _) => cel.name.clone(),
            (None, Some((_, by))) => {
                missing = true;
                by.timing(frame).map_or("No drawing".into(), |name| format!("{name} (not drawn yet)"))
            }
            (None, None) => "No drawing".into(),
        };
    } else if layer.is_some_and(|l| scene.layers.contains_key(l) && cmd::layer_holds(scene, l) != Some(cmd::Holds::Effects)) {
        drawing = "No drawing".into();
    }
    let length = scene.info.length;
    Info { path, drawing, missing, frame: format!("Frame {} of {length}", frame + 1) }
}

/// Shows it in the lower left corner of the view, faint enough to draw under.
pub fn paint(ui: &Ui, view: Rect, info: &Info) {
    if view.width() < 240.0 || view.height() < 120.0 {
        return;
    }
    let painter = ui.painter_at(view);
    let most = (view.width() * 0.6).max(200.0);
    let light = |a: u8| Color32::from_white_alpha(a);
    let small = FontId::proportional(11.5);
    let row = |parts: Vec<(String, FontId, Color32)>| {
        let mut job = eframe::egui::text::LayoutJob::default();
        for (text, font, color) in parts {
            job.append(&text, 0.0, eframe::egui::TextFormat { font_id: font, color, ..Default::default() });
        }
        job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(most);
        painter.layout_job(job)
    };
    let last = info.path.len().saturating_sub(1);
    let mut path = vec![];
    for (i, part) in info.path.iter().enumerate() {
        if i > 0 {
            path.push(("  /  ".to_string(), small.clone(), light(70)));
        }
        path.push((part.clone(), small.clone(), light(if i == last { 220 } else { 130 })));
    }
    let title = if info.drawing.is_empty() { info.frame.clone() } else { info.drawing.clone() };
    let color = if info.missing { crate::controls::KEYED.gamma_multiply(0.9) } else { light(230) };
    let mut second = vec![(title, FontId::proportional(14.0), color)];
    if !info.drawing.is_empty() {
        second.push((format!("    {}", info.frame), small, light(130)));
    }
    let (top, bottom) = (row(path), row(second));
    let size = vec2(top.size().x.max(bottom.size().x), top.size().y + 3.0 + bottom.size().y);
    let place = Align2::LEFT_BOTTOM.align_size_within_rect(size, view.shrink2(vec2(22.0, 19.0)));
    painter.rect_filled(place.expand2(vec2(10.0, 7.0)), 6.0, Color32::from_black_alpha(130));
    let below = place.min + vec2(0.0, top.size().y + 3.0);
    painter.galley(place.min, top, Color32::WHITE);
    painter.galley(below, bottom, Color32::WHITE);
}
