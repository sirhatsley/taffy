//! Draws every brush that comes with the program, in the order of its list.
//! `cargo run --release -p studio-render --example brushes brushes.png`
use std::collections::BTreeMap;
use studio_compiler::{Action, Compiler, Pointer, Registry, Use};
use studio_model::json::Object;
use studio_model::{commands as cmd, *};
use studio_render::{Renderer, View};

const CELL: [f32; 2] = [420.0, 130.0];
const COLUMNS: usize = 4;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let to = std::env::args().nth(1).ok_or("Where should the picture go?")?;
    let mut e = Editor::new(Scene::new("Brushes", 1));
    let (t, layer) = cmd::add_layer(e.scene(), &Id::root(), "layer")?;
    e.apply(t)?;
    e.apply(cmd::add_drawing(e.scene(), &layer, 0)?.0)?;
    let compiler = Compiler::new(Registry::builtin());
    let kind = compiler.registry().get(cmd::STROKE, 1).ok_or("no strokes")?;
    let block = e.scene().active_block(&layer, 0).ok_or("no block")?.block.places.clone();
    let node = e.scene().groups[&block].nodes.iter().find(|n| e.scene().nodes[*n].kind == cmd::STROKE).ok_or("no node")?.clone();
    for (i, preset) in kind.presets().iter().enumerate() {
        println!("{:>2} {:<20}{}", i + 1, preset.group, preset.name);
        let mut values: Object = vec![];
        let given: Object = preset.values.iter().map(|(name, v)| (name.to_string(), v.value())).collect();
        kind.tools()[0].apply(&given, &mut values);
        if ["Leaves", "Grass", "Confetti", "Petals", "Stars", "Colored pencil"].contains(&preset.name) {
            values.push(("color".into(), Color::Fixed { space: "linear-srgb".into(), rgba: [0.1, 0.35, 0.08, 1.0] }.write()));
        }
        let scene = e.scene().clone();
        let with = Use { tool_values: &values, tool: Some(preset.tool), ..Use::new(&scene) };
        let corner = [(i % COLUMNS) as f32 * CELL[0], (i / COLUMNS) as f32 * CELL[1]];
        // A wave, and a quick short line under it.
        let wave = |t: f32| [corner[0] + 45.0 + 330.0 * t, corner[1] + 62.0 - 34.0 * (t * std::f32::consts::TAU).sin()];
        let flick = |t: f32| [corner[0] + 60.0 + 130.0 * t, corner[1] + 112.0 - 26.0 * t * t];
        for (path, count) in [(&wave as &dyn Fn(f32) -> [f32; 2], 160), (&flick, 14)] {
            let effect = scene.effect_inside(&layer, &node, 0).ok_or("no effect")?;
            let mut gesture = compiler.gesture(&with, &effect).ok_or("no gesture")?;
            let pens: Vec<Pointer> = (0..=count).map(|n| {
                let t = n as f32 / count as f32;
                Pointer { action: Action::Drag, at: path(t), pressure: Some((t * std::f32::consts::PI).sin().max(0.02).powf(0.8)), shift: false, ctrl: false }
            }).collect();
            compiler.gesture_pen(&with, &effect, &mut *gesture, &pens);
            if let Some(art) = compiler.gesture_finish(&with, &effect, gesture).art {
                let cel = e.scene().cel_at(&layer, 0).ok_or("no cel")?.clone();
                let new = art.strokes.last().cloned();
                e.apply(cmd::edit_art(e.scene(), &cel, "", |a| a.strokes.extend(new))?)?;
            }
        }
    }
    let mut compiler = compiler;
    let start = std::time::Instant::now();
    let frame = compiler.compile(e.scene(), &BTreeMap::new(), 0);
    println!("{} curves in {:.1?}", compiler.geometry().curves().len(), start.elapsed());
    let rows = kind_count(&compiler).div_ceil(COLUMNS);
    let size = [CELL[0] * COLUMNS as f32, CELL[1] * rows as f32].map(|n| n as u32);
    let start = std::time::Instant::now();
    let image = Renderer::new()?.render(&compiler, &frame, &View { origin: [0.0; 2], pixel_size: 1.0, size }, 12)?;
    println!("drawn in {:.1?}", start.elapsed());
    Ok(image.write_png(std::fs::File::create(to)?)?)
}

fn kind_count(compiler: &Compiler) -> usize {
    compiler.registry().get(cmd::STROKE, 1).map_or(0, |k| k.presets().len())
}
