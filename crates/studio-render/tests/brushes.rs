//! Brushes are worked out twice: in the shader, and in `studio_compiler::ink` for
//! small pictures. This checks that both are the same. It needs a graphics driver.

use std::collections::BTreeMap;
use studio_compiler::shape::Shape;
use studio_compiler::{Compiler, NodeType, Registry, ink};
use studio_model::commands as cmd;
use studio_model::json::{Object, Value};
use studio_model::*;
use studio_render::{Image, Renderer, View};

const SIZE: [u32; 2] = [260, 120];

fn draw(renderer: &mut Renderer, stroke: &Stroke, samples: u32) -> Image {
    let mut e = Editor::new(Scene::new("Test", 1));
    let (t, layer) = cmd::add_layer(e.scene(), &Id::root(), "layer").unwrap();
    e.apply(t).unwrap();
    e.apply(cmd::add_drawing(e.scene(), &layer, 0).unwrap().0).unwrap();
    e.apply(cmd::draw_stroke(e.scene(), &layer, 0, stroke.clone(), false).unwrap()).unwrap();
    let mut compiler = Compiler::new(Registry::builtin());
    let frame = compiler.compile(e.scene(), &BTreeMap::new(), 0);
    assert_eq!(frame.problems, []);
    renderer.render(&compiler, &frame, &View { origin: [0.0; 2], pixel_size: 1.0, size: SIZE }, samples).unwrap()
}

/// A stroke that crosses itself, and is widest in the middle.
fn stroke(brush: Object, wide: f32, pencil: bool) -> Stroke {
    let point = |position, handle: [f32; 2], width: f32| StrokePoint { path: PathPoint { position, handle_in: handle.map(|n| -n), handle_out: handle }, width };
    let width = |part: f32| if pencil { part } else { part * wide };
    let points = vec![point([30.0, 80.0], [60.0, -80.0], width(0.3)), point([170.0, 60.0], [10.0, 60.0], width(1.0)), point([120.0, 45.0], [-40.0, -20.0], width(0.7)), point([230.0, 40.0], [30.0, 5.0], width(0.1))];
    let color = Color::Fixed { space: "linear-srgb".into(), rgba: [0.8, 0.2, 0.05, 0.9] };
    Stroke { id: Id::new("s"), color, points, pencil: pencil.then_some(wide), brush, extra: vec![] }
}

fn presets() -> Vec<(&'static str, Object, f32)> {
    let registry = Registry::builtin();
    let kind: &dyn NodeType = registry.get(cmd::STROKE, 1).unwrap();
    let one = |p: &studio_compiler::ToolPreset| {
        let values: Object = p.values.iter().map(|(name, v)| (name.to_string(), v.value())).collect();
        let size = values.iter().find(|v| v.0 == "size").map_or(8.0, |v| v.1.as_float().unwrap()).min(40.0);
        (p.name, values, size)
    };
    kind.presets().iter().map(one).collect()
}

#[test]
fn the_shader_and_the_small_pictures_agree_for_every_brush() {
    let mut renderer = Renderer::new().unwrap();
    // The same places within pixels as `studio_main` uses.
    let hash = |value: [u32; 2]| {
        let mut h = value.map(|v| v.wrapping_mul(1664525).wrapping_add(1013904223));
        for _ in 0..2 {
            h[0] = h[0].wrapping_add(h[1].wrapping_mul(1664525));
            h[1] = h[1].wrapping_add(h[0].wrapping_mul(1664525));
            h = h.map(|n| n ^ (n >> 16));
        }
        h.map(|n| (n >> 8) as f32 / 16777216.0)
    };
    for (i, (name, values, size)) in presets().into_iter().enumerate() {
        let stroke = stroke(ink::save(&values, size, 0.1, 1.0, 40 + i as u32), size, i % 5 == 4);
        let image = draw(&mut renderer, &stroke, 1);
        let Some(shape) = Shape::stroke(&stroke).filter(|_| !stroke.brush.is_empty()) else { continue };
        let (mut differ, mut covered) = (0, 0);
        for (at, pixel) in image.pixels.iter().enumerate() {
            let (x, y) = (at as u32 % SIZE[0], at as u32 / SIZE[0]);
            let j = hash([x, y]);
            let own = ink::color_at(&shape, [0.72, 0.18, 0.045, 0.9], [x as f32 + j[0], y as f32 + j[1]]);
            differ += u32::from((0..4).any(|k| (own[k] - pixel[k]).abs() > 0.02));
            covered += u32::from(pixel[3] > 0.0);
        }
        // Samples exactly at an edge can end up on either side of it.
        assert!(covered > 100, "{name} draws nothing");
        assert!(differ <= 12 + covered / 200, "{name}: {differ} of {covered} differ");
    }
}

#[test]
fn a_brush_with_the_usual_settings_is_a_plain_stroke() {
    let mut renderer = Renderer::new().unwrap();
    let values: Object = vec![("size".into(), Value::float(20.0)), ("roundness".into(), Value::float(100.0)), ("tip".into(), Value::text("Line")), ("flow".into(), Value::float(100.0))];
    assert_eq!(ink::save(&values, 20.0, 0.1, 1.0, 5), vec![]);
    // The slower way gives the same picture. Bumps without any height force it.
    let slow = vec![("bristles".to_string(), Value::float(0.0))];
    let plain = draw(&mut renderer, &stroke(vec![], 20.0, false), 4);
    let other = draw(&mut renderer, &stroke(slow, 20.0, false), 4);
    let differ = plain.pixels.iter().zip(&other.pixels).filter(|(a, b)| (0..4).any(|k| (a[k] - b[k]).abs() > 0.001)).count();
    assert!(differ < 20, "{differ}");
}

#[test]
fn a_flat_nib_is_wide_in_one_direction_and_flat_ends_are_straight() {
    let mut renderer = Renderer::new().unwrap();
    let line = |to: [f32; 2], brush| {
        let third = [(to[0] - 60.0) / 3.0, (to[1] - 60.0) / 3.0];
        let point = |position| StrokePoint { path: PathPoint { position, handle_in: third.map(|n| -n), handle_out: third }, width: 30.0 };
        Stroke { points: vec![point([60.0, 60.0]), point(to)], ..stroke(brush, 30.0, false) }
    };
    let height = |image: &Image, x: u32| (0..SIZE[1]).filter(|y| image.pixels[(y * SIZE[0] + x) as usize][3] > 0.0).count();
    let flat = ink::save(&vec![("roundness".into(), Value::float(10.0))], 30.0, 0.1, 1.0, 1);
    let image = draw(&mut renderer, &line([200.0, 60.0], flat.clone()), 4);
    assert!((2..=5).contains(&height(&image, 130)), "{}", height(&image, 130));
    // Upright, the same nib draws at its full width.
    let image = draw(&mut renderer, &line([60.0, 100.0], flat), 4);
    let wide = (0..SIZE[0]).filter(|x| image.pixels[(80 * SIZE[0] + x) as usize][3] > 0.0).count();
    assert!((29..=32).contains(&wide), "{wide}");
    let ends = ink::save(&vec![("flat".into(), Value::Bool(true))], 30.0, 0.1, 1.0, 1);
    let image = draw(&mut renderer, &line([200.0, 60.0], ends), 4);
    let columns: Vec<usize> = [50, 58, 61, 100, 198, 201, 210].map(|x| height(&image, x)).to_vec();
    assert_eq!((columns[0], columns[1], columns[5], columns[6]), (0, 0, 0, 0));
    assert!(columns[2..5].iter().all(|h| (29..=32).contains(h)), "{columns:?}");
}

#[test]
fn line_boil_changes_the_texture_and_can_leave_the_line_alone() {
    let mut renderer = Renderer::new().unwrap();
    let mut boiled = |brush: Object, texture: f32, frame: i32| {
        let mut e = Editor::new(Scene::new("Test", 8));
        let (t, drawing) = cmd::add_layer(e.scene(), &Id::root(), "drawing").unwrap();
        e.apply(t).unwrap();
        e.apply(cmd::add_drawing(e.scene(), &drawing, 0).unwrap().0).unwrap();
        // It holds for the whole scene.
        let block = e.scene().layers[&drawing].blocks[0].clone();
        e.apply(cmd::fit_block(e.scene(), &block, 8).unwrap()).unwrap();
        e.apply(cmd::draw_stroke(e.scene(), &drawing, 0, stroke(brush, 30.0, false), false).unwrap()).unwrap();
        let (t, boil) = cmd::add_layer(e.scene(), &Id::root(), "boil").unwrap();
        e.apply(t).unwrap();
        let mut node = Node::new("core.boil");
        node.params = vec![("amount".into(), Value::float(0.0)), ("texture".into(), Value::float(texture))];
        e.apply(cmd::add_node(e.scene(), &boil, node, 0, 8).unwrap().0).unwrap();
        e.apply(cmd::connect(e.scene(), &drawing, &boil, "image")).unwrap();
        let mut compiler = Compiler::new(Registry::builtin());
        let frame = compiler.compile(e.scene(), &BTreeMap::new(), frame);
        assert_eq!(frame.problems, []);
        renderer.render(&compiler, &frame, &View { origin: [0.0; 2], pixel_size: 1.0, size: SIZE }, 4).unwrap()
    };
    let differ = |a: &Image, b: &Image| a.pixels.iter().zip(&b.pixels).filter(|(a, b)| (a[3] - b[3]).abs() > 0.1).count();
    let brush = |values: &[(&str, Value)]| ink::save(&values.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(), 30.0, 0.1, 1.0, 3);
    let textured = [
        ("grain", brush(&[("grain", Value::text("Paper"))])),
        ("streaks", brush(&[("grain", Value::text("Streaks"))])),
        ("edge", brush(&[("rough", Value::float(80.0))])),
        ("bristles", brush(&[("bristles", Value::float(12.0)), ("dry", Value::float(70.0))])),
    ];
    for (name, values) in textured {
        // By default, every frame is another one, until the four versions repeat.
        let first = boiled(values.clone(), 100.0, 0);
        assert!(differ(&first, &boiled(values.clone(), 100.0, 1)) > 100, "{name}");
        assert!(boiled(values.clone(), 100.0, 4) == first, "{name}");
        assert!(boiled(values.clone(), 0.0, 0) == boiled(values, 0.0, 1), "{name}");
    }
    assert!(boiled(vec![], 100.0, 0) == boiled(vec![], 100.0, 1), "a plain line has no texture");
}
