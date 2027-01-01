//! Draws the example plugin, and takes it away again.

use std::path::Path;
use studio_compiler::{Compiler, Registry};
use studio_model::json::Value;
use studio_model::{Editor, Id, Node, Scene, commands as cmd};
use studio_plugins::Package;
use studio_render::{Renderer, View};

fn add(e: &mut Editor, input: Option<&Id>, kind: &str, params: &[(&str, f32)]) -> Id {
    let (t, layer) = cmd::add_layer(e.scene(), &Id::root(), "a").unwrap();
    e.apply(t).unwrap();
    let mut node = Node::new(kind);
    node.params = params.iter().map(|(name, n)| (name.to_string(), Value::float(*n))).collect();
    e.apply(cmd::add_node(e.scene(), &layer, node, 0, 1).unwrap().0).unwrap();
    if let Some(input) = input {
        e.apply(cmd::connect(e.scene(), input, &layer, "image")).unwrap();
    }
    layer
}

#[test]
fn a_plugin_is_drawn_and_can_go_while_the_program_runs() {
    let package = Package::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/taffy-examples")).unwrap();
    let mut registry = Registry::builtin();
    package.add_to(&mut registry).unwrap();
    let mut e = Editor::new(Scene::new("Test", 1));
    // One ray and one gap, so the lower half is light. Then a line across the first row.
    let rays = add(&mut e, None, "taffy-examples.sunburst", &[("middleX", 8.0), ("middleY", 8.0), ("rays", 1.0)]);
    let glass = add(&mut e, Some(&rays), "taffy-examples.magnifier", &[("middleX", 0.0), ("middleY", 0.0), ("radius", 1.0)]);
    add(&mut e, Some(&glass), "taffy-examples.scanlines", &[("strength", 1.0), ("height", 32.0)]);

    let mut renderer = Renderer::new().unwrap();
    let view = View { origin: [0.0; 2], pixel_size: 1.0, size: [16, 16] };
    let mut compiler = Compiler::new(registry.clone());
    let frame = compiler.compile(e.scene(), &Default::default(), 0);
    assert!(frame.problems.is_empty(), "{:?}", frame.problems);
    let image = renderer.render(&compiler, &frame, &view, 4).unwrap();
    let at = |x: usize, y: usize| image.pixels[y * 16 + x];
    let ([top, ..], [_, green, ..]) = (at(8, 0), at(8, 14));
    assert!(top < 0.05, "the line makes it dark: {top}");
    assert!(green > 0.5, "the light color has more green: {green}");
    assert_eq!(at(3, 14)[3], 1.0);

    compiler.set_registry(Registry::builtin());
    let without = compiler.compile(e.scene(), &Default::default(), 0);
    assert_eq!((without.layers.len(), without.problems.len()), (0, 3));
    let empty = renderer.render(&compiler, &without, &view, 1).unwrap();
    assert!(empty.pixels.iter().all(|p| *p == [0.0; 4]));
    // And back again, with the same picture.
    compiler.set_registry(registry);
    let frame = compiler.compile(e.scene(), &Default::default(), 0);
    assert_eq!(renderer.render(&compiler, &frame, &view, 4).unwrap(), image);
}
