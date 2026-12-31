//! The smallest sample project: a plain figure walking on the spot. `runner` has
//! the one with a real character.

use crate::Result;
use std::path::Path;
use studio_model::commands::{self as cmd, Refused};
use studio_model::json::Value;
use studio_model::{Color, ColorModel, Editor, Fill, Id, NamedColor, Node, PathPoint, Project, Scene, Stroke, StrokePoint};
use studio_model::{Transaction, store};

/// Width at each point of a tapering limb.
const LIMB: [f32; 3] = [58.0, 46.0, 30.0];

pub fn write(dir: &Path) -> Result<()> {
    new_folder(dir)?;
    let mut project = Project::new("Demo");
    let model = Id::new("cm");
    let mut colors = ColorModel { name: "Walker".into(), colors: Default::default(), extra: vec![] };
    let mut color = |name: &str, rgba| {
        let id = Id::new("k");
        let named = NamedColor { name: name.into(), space: "linear-srgb".into(), rgba, extra: vec![] };
        colors.colors.insert(id.clone(), named);
        Color::Named { model: model.clone(), color: id }
    };
    let line = color("Line", [0.01, 0.01, 0.03, 1.0]);
    let shirt = color("Shirt", [0.85, 0.12, 0.06, 1.0]);
    let skin = color("Skin", [0.85, 0.47, 0.28, 1.0]);
    let near = color("Near limbs", [0.05, 0.13, 0.42, 1.0]);
    let far = color("Far limbs", [0.02, 0.05, 0.17, 1.0]);
    project.color_models.insert(model, colors);

    let mut e = Editor::new(Scene::new("Walk test", 48));
    let character = add(&mut e, |s| cmd::add_group(s, &Id::root(), "Character"))?;
    // New rows go in front, so these are added from back to front.
    let far_arm = add(&mut e, |s| cmd::add_layer(s, &character, "far arm"))?;
    let far_leg = add(&mut e, |s| cmd::add_layer(s, &character, "far leg"))?;
    let near_leg = add(&mut e, |s| cmd::add_layer(s, &character, "near leg"))?;
    let torso = add(&mut e, |s| cmd::add_layer(s, &character, "torso"))?;
    let lean = add(&mut e, |s| cmd::add_layer(s, &character, "torso lean"))?;
    let near_arm = add(&mut e, |s| cmd::add_layer(s, &character, "near arm"))?;

    // Limbs are new cels on every second frame of a looping 16-frame walk.
    let limbs = [
        (&far_arm, [960.0, 430.0], 0.5, 125.0, &far, 0.25),
        (&far_leg, [960.0, 640.0], 0.0, 160.0, &far, -0.35),
        (&near_leg, [960.0, 640.0], 0.5, 160.0, &near, -0.35),
        (&near_arm, [960.0, 430.0], 0.0, 125.0, &near, 0.25),
    ];
    for (layer, root, phase, length, color, bend) in limbs {
        let block = add(&mut e, |s| cmd::add_drawing(s, layer, 0))?;
        act(&mut e, |s| cmd::resize_block(s, &block, 16))?;
        for frame in (0..16).step_by(2) {
            let turn = (frame as f32 / 16.0 + phase) * std::f32::consts::TAU;
            let swing = 0.55 * turn.sin();
            let bend = bend * (1.0 + turn.cos());
            let step = |from: [f32; 2], angle: f32| [from[0] + length * angle.sin(), from[1] + length * angle.cos()];
            let middle = step(root, swing);
            let points = [root, middle, step(middle, swing + bend)];
            let limb = stroke(&points, &LIMB, color.clone());
            act(&mut e, |s| cmd::draw_stroke(s, layer, frame, limb, true))?;
        }
        act(&mut e, |s| cmd::set_looping(s, &block, true))?;
        act(&mut e, |s| cmd::resize_block(s, &block, 48))?;
    }

    // The torso is one drawing held for the whole shot.
    let block = add(&mut e, |s| cmd::add_drawing(s, &torso, 0))?;
    act(&mut e, |s| cmd::resize_block(s, &block, 48))?;
    let body = [
        smooth([905.0, 400.0], [0.0, -45.0]),
        smooth([960.0, 360.0], [40.0, 0.0]),
        smooth([1015.0, 400.0], [6.0, 90.0]),
        smooth([1000.0, 655.0], [-20.0, 25.0]),
        smooth([920.0, 655.0], [-20.0, -25.0]),
    ];
    let head = [
        smooth([890.0, 265.0], [0.0, -45.0]),
        smooth([965.0, 180.0], [50.0, 0.0]),
        smooth([1045.0, 270.0], [0.0, 55.0]),
        smooth([965.0, 350.0], [-50.0, 0.0]),
    ];
    for (outline, color) in [(&body[..], shirt), (&head[..], skin)] {
        let fill = Fill { id: Id::new("f"), color, contours: vec![outline.to_vec()], extra: vec![] };
        act(&mut e, |s| cmd::add_fill(s, &torso, 0, fill))?;
        let points: Vec<StrokePoint> = outline
            .iter()
            .chain(&outline[..1])
            .enumerate()
            .map(|(i, p)| StrokePoint { path: *p, width: if i % 2 == 0 { 4.0 } else { 9.0 } })
            .collect();
        let stroke = Stroke { id: Id::new("s"), color: line.clone(), points, pencil: None, brush: vec![], extra: vec![] };
        act(&mut e, |s| cmd::draw_stroke(s, &torso, 0, stroke, false))?;
    }
    let mut node = Node::new("core.transform");
    node.params = [("rotation", 5), ("pivotX", 960), ("pivotY", 650)]
        .map(|(name, n)| (name.to_string(), Value::int(n)))
        .to_vec();
    add(&mut e, |s| cmd::add_node(s, &lean, node, 0, 48))?;
    e.apply(cmd::connect(e.scene(), &torso, &lean, "image"))?;

    project.scenes.push(e.scene().info.id.clone());
    save(dir, &project, &e)
}

/// Refuses to write over anything.
pub fn new_folder(dir: &Path) -> Result<()> {
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()).into());
    }
    Ok(())
}

pub fn save(dir: &Path, project: &Project, e: &Editor) -> Result<()> {
    store::save_scene(dir, e.scene(), None)?;
    store::save_project(dir, project)?;
    println!("Created {}", dir.display());
    Ok(())
}

pub fn add(e: &mut Editor, f: impl FnOnce(&Scene) -> std::result::Result<(Transaction, Id), Refused>) -> Result<Id> {
    let (transaction, id) = f(e.scene())?;
    e.apply(transaction)?;
    Ok(id)
}

pub fn act(e: &mut Editor, f: impl FnOnce(&Scene) -> std::result::Result<Transaction, Refused>) -> Result<()> {
    let transaction = f(e.scene())?;
    e.apply(transaction)?;
    Ok(())
}

/// A point with matching handles on both sides.
fn smooth(position: [f32; 2], handle: [f32; 2]) -> PathPoint {
    PathPoint { position, handle_in: handle.map(|n| -n), handle_out: handle }
}

/// A smooth stroke through some points.
fn stroke(points: &[[f32; 2]], widths: &[f32], color: Color) -> Stroke {
    let last = points.len() - 1;
    let point = |i: usize| {
        let (before, after) = (points[i.saturating_sub(1)], points[(i + 1).min(last)]);
        let handle = [0, 1].map(|k| (after[k] - before[k]) / if i == 0 || i == last { 3.0 } else { 6.0 });
        StrokePoint { path: smooth(points[i], handle), width: widths[i] }
    };
    Stroke { id: Id::new("s"), color, points: (0..=last).map(point).collect(), pencil: None, brush: vec![], extra: vec![] }
}
