//! Times drawing, with and without tiles.
//! `cargo run --release -p studio-render --example speed [project folder]`
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};
use studio_compiler::{Compiler, Frame, Registry};
use studio_model::{commands as cmd, *};
use studio_render::{Renderer, View};

const SIZE: [u32; 2] = [1920, 1080];
const SAMPLES: u32 = 4;

/// Drawings of `strokes` short strokes, each within a square of `width`. With
/// `spread`, the drawings are placed around the screen instead of stacked.
fn scene(drawings: i32, strokes: i32, width: f32, spread: bool) -> Scene {
    let mut e = Editor::new(Scene::new("Speed", 1));
    for d in 0..drawings {
        let (t, layer) = cmd::add_layer(e.scene(), &Id::root(), "layer").unwrap();
        e.apply(t).unwrap();
        e.apply(cmd::add_drawing(e.scene(), &layer, 0).unwrap().0).unwrap();
        let cel = e.scene().cel_at(&layer, 0).unwrap().clone();
        let mut c = Cel::clone(&e.scene().cels[&cel]);
        // Evenly scattered positions from 0 to 1.
        let scatter = |n: i32| [0.754877_f32, 0.569840].map(|k| (n as f32 * k).fract());
        let corner = if spread { scatter(d) } else { [0.0; 2] };
        let room = [SIZE[0] as f32 - width, SIZE[1] as f32 - width].map(|n| n.max(0.0));
        let stroke = |s: i32| {
            let [x, y] = scatter(s + d * 7);
            let start = [corner[0] * room[0] + x * width * 0.8, corner[1] * room[1] + y * width * 0.8];
            let points = (0..4).map(|i| {
                let i = i as f32 / 3.0 * width * 0.2;
                let path = PathPoint { position: [start[0] + i, start[1] + i * x], handle_in: [-width / 60.0, 4.0], handle_out: [width / 60.0, -4.0] };
                StrokePoint { path, width: 3.0 }
            });
            let color = Color::Fixed { space: "linear-srgb".into(), rgba: [x, y, 0.0, 1.0] };
            Stroke { id: Id::new("s"), color, points: points.collect(), pencil: None, brush: vec![], extra: vec![] }
        };
        c.art.as_mut().unwrap().strokes = (0..strokes).map(stroke).collect();
        e.apply(Transaction::new("art", vec![Edit::Cel(cel, Some(c.into()))])).unwrap();
    }
    e.scene().clone()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut renderer = Renderer::new()?;
    println!("{}\n{} x {} pixels, {SAMPLES} samples each, median of up to 5\n", renderer.gpu(), SIZE[0], SIZE[1]);
    println!("{:<34}{:>8}{:>8}{:>12}{:>12}{:>12}", "scene", "layers", "curves", "setup", "draw", "Msamples/s");

    let mut compiler = Compiler::new(Registry::builtin());
    let mut scenes: Vec<(String, Frame, usize, [u32; 2])> = vec![];
    for (name, scene) in [
        ("100 small drawings, 10 strokes", scene(100, 10, 200.0, true)),
        ("10 large drawings, 100 strokes", scene(10, 100, 1080.0, true)),
        ("20 full drawings, 300 strokes", scene(20, 300, 1900.0, false)),
    ] {
        let before = compiler.geometry().curves().len();
        let frame = compiler.compile(&scene, &BTreeMap::new(), 0);
        scenes.push((name.into(), frame, compiler.geometry().curves().len() - before, SIZE));
    }
    if let Some(dir) = std::env::args().nth(1) {
        let project = store::load_project(Path::new(&dir))?.value;
        let scene = store::load_scene(Path::new(&dir), project.scenes.first().ok_or("no scenes")?)?.value;
        let before = compiler.geometry().curves().len();
        let frame = compiler.compile(&scene, &project.color_models, 0);
        scenes.push((project.name, frame, compiler.geometry().curves().len() - before, project.resolution));
    }

    for (name, frame, curves, resolution) in &scenes {
        let view = View::whole(*resolution, SIZE);
        for tile_size in [u32::MAX, 64, 32, 16] {
            renderer.tile_size = tile_size;
            // Drivers finish building a shader when it is first used.
            let small = View { size: [8, 8], ..view };
            renderer.render(&compiler, frame, &small, 1)?;
            let mut times: Vec<(Duration, Duration)> = vec![];
            let began = Instant::now();
            // Five runs, or fewer if they are very slow.
            while times.len() < 5 && (times.is_empty() || began.elapsed() < Duration::from_secs(4)) {
                let start = Instant::now();
                let mut picture = renderer.start(&compiler, frame, &view)?;
                let drawing = Instant::now();
                renderer.add_samples(&mut picture, SAMPLES)?;
                times.push((drawing.elapsed(), drawing - start));
            }
            times.sort();
            let (draw, setup) = times[times.len() / 2];
            let label = if tile_size == u32::MAX { format!("{name}, no tiles") } else { format!("  {tile_size} pixel tiles") };
            let speed = f64::from(SIZE[0] * SIZE[1] * SAMPLES) / draw.as_secs_f64() / 1e6;
            println!("{label:<43}{:>5}{:>8}{setup:>12.1?}{draw:>12.1?}{speed:>12.1}", frame.layers.len(), curves);
        }
    }
    Ok(())
}
