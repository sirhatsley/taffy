use std::collections::BTreeMap;
use std::sync::Arc;
use studio_compiler::shape::{Kind, Shape};
use studio_compiler::*;
use studio_model::commands as cmd;
use studio_model::*;

fn stroke(red: f32) -> Stroke {
    let point = |x| StrokePoint { path: PathPoint { position: [x, 0.0], ..Default::default() }, width: 2.0 };
    let color = Color::Fixed { space: "linear-srgb".into(), rgba: [red, 0.0, 0.0, 1.0] };
    Stroke { id: Id::new("s"), color, points: vec![point(0.0), point(10.0)], pencil: None, brush: vec![], extra: vec![] }
}

fn run(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<(Transaction, Id), cmd::Refused>) -> Id {
    let (t, id) = f(e.scene()).unwrap();
    e.apply(t).unwrap();
    id
}
fn act(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<Transaction, cmd::Refused>) {
    let t = f(e.scene()).unwrap();
    e.apply(t).unwrap();
}

/// Adds a layer with a drawing on frames 0 to 9, whose stroke is `red`.
fn drawing(e: &mut Editor, parent: &Id, red: f32) -> Id {
    let layer = run(e, |s| cmd::add_layer(s, parent, "layer"));
    let block = run(e, |s| cmd::add_drawing(s, &layer, 0));
    act(e, |s| cmd::resize_block(s, &block, 10));
    act(e, |s| cmd::draw_stroke(s, &layer, 0, stroke(red), false));
    layer
}
fn modifier(e: &mut Editor, kind: &str, start: i32, length: i32) -> Id {
    let layer = run(e, |s| cmd::add_layer(s, &Id::root(), "modifier"));
    run(e, |s| cmd::add_node(s, &layer, Node::new(kind), start, length));
    layer
}
fn connect(e: &mut Editor, from: &Id, to: &Id) {
    let t = cmd::connect(e.scene(), from, to, "image");
    e.apply(t).unwrap();
}

/// What a layer shows first.
fn on(e: &Editor, layer: &Id) -> Id {
    e.scene().placed_on(layer)[0].clone()
}

fn editor() -> Editor {
    Editor::new(Scene::new("Shot", 48))
}
fn compiler() -> Compiler {
    Compiler::new(Registry::builtin())
}
fn compile(c: &mut Compiler, e: &Editor, frame: i32) -> Frame {
    c.compile(e.scene(), &BTreeMap::new(), frame)
}
/// A frame to compare. The shader can also have programs that it doesn't use.
fn without_shader(c: &mut Compiler, e: &Editor, frame: i32) -> Frame {
    Frame { shader: "".into(), ..compile(c, e, frame) }
}
/// The red of each layer's stroke, front to back. Shapes are added in layer order.
fn reds(frame: &Frame) -> Vec<f32> {
    frame.shapes.iter().map(|s| s.color[0]).collect()
}

#[test]
fn drawings_share_a_program_and_edits_do_not_change_the_shader() {
    let (mut e, mut c) = (editor(), compiler());
    drawing(&mut e, &Id::root(), 1.0);
    assert_eq!(compile(&mut c, &e, 0).layers.len(), 1);
    let (version, shader) = (c.program_count(), c.shader());
    let layer = drawing(&mut e, &Id::root(), 2.0);
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 5, stroke(3.0), true));
    act(&mut e, |s| cmd::set_depth(s, &layer, -5));
    for frame in 0..12 {
        compile(&mut c, &e, frame);
    }
    assert_eq!((c.program_count(), c.shader()), (version, shader));
}

#[test]
fn prepare_generates_every_program_the_timeline_needs() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let transform = modifier(&mut e, "core.transform", 3, 4);
    connect(&mut e, &layer, &transform);
    let opacity = modifier(&mut e, "core.opacity", 5, 4);
    connect(&mut e, &transform, &opacity);
    c.prepare(e.scene());
    assert_eq!(c.program_count(), 4, "plain, transformed, both, faded");
    for frame in 0..48 {
        compile(&mut c, &e, frame);
    }
    assert_eq!(c.program_count(), 4);
}

#[test]
fn rows_are_front_to_back_and_depth_overrides_them() {
    let (mut e, mut c) = (editor(), compiler());
    let far = drawing(&mut e, &Id::root(), 1.0);
    let group = run(&mut e, |s| cmd::add_group(s, &Id::root(), "group"));
    let low = drawing(&mut e, &group, 2.0);
    let high = drawing(&mut e, &group, 3.0);
    drawing(&mut e, &Id::root(), 4.0);
    assert_eq!(reds(&compile(&mut c, &e, 0)), [4.0, 3.0, 2.0, 1.0]);
    // An outside layer sits between two layers of a group.
    act(&mut e, |s| cmd::set_depth(s, &high, 2));
    act(&mut e, |s| cmd::set_depth(s, &far, 1));
    assert_eq!(reds(&compile(&mut c, &e, 0)), [3.0, 1.0, 4.0, 2.0]);
    // A group's depth adds to its layers', and ties keep row order.
    act(&mut e, |s| cmd::set_depth(s, &group, 1));
    assert_eq!(reds(&compile(&mut c, &e, 0)), [3.0, 2.0, 1.0, 4.0]);
    act(&mut e, |s| cmd::set_depth(s, &low, i32::MAX));
    act(&mut e, |s| cmd::set_depth(s, &high, i32::MIN));
    assert_eq!(reds(&compile(&mut c, &e, 0)), [2.0, 1.0, 4.0, 3.0]);
}

#[test]
fn inactive_modifiers_pass_their_input_and_inactive_drawings_show_nothing() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let transform = modifier(&mut e, "core.transform", 3, 4);
    connect(&mut e, &layer, &transform);
    // A drawing uses two nodes, and the transform a third.
    let slots: Vec<usize> = [0, 3, 6, 7, 9, 10].map(|f| compile(&mut c, &e, f).slots.len()).into();
    assert_eq!(slots, [2, 3, 3, 2, 2, 0]);
}

#[test]
fn transforms_keep_layers_apart_and_opacity_joins_them() {
    let (mut e, mut c) = (editor(), compiler());
    let (a, b) = (drawing(&mut e, &Id::root(), 1.0), drawing(&mut e, &Id::root(), 2.0));
    let (transform, opacity) = (modifier(&mut e, "core.transform", 0, 10), modifier(&mut e, "core.opacity", 0, 10));
    let both = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new(cmd::COMPOSITE), [0.0; 2]));
    connect(&mut e, &a, &both);
    connect(&mut e, &b, &both);
    connect(&mut e, &both, &transform);
    let frame = compile(&mut c, &e, 0);
    assert_eq!((frame.layers.len(), frame.slots.len()), (2, 6));
    connect(&mut e, &transform, &opacity);
    let frame = compile(&mut c, &e, 0);
    assert_eq!((frame.layers.len(), frame.slots.len()), (1, 7));
}

#[test]
fn a_drawing_used_twice_is_uploaded_once() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    for _ in 0..2 {
        let transform = modifier(&mut e, "core.transform", 0, 10);
        connect(&mut e, &layer, &transform);
    }
    let frame = compile(&mut c, &e, 0);
    assert_eq!((frame.layers.len(), frame.shapes.len()), (2, 1));
}

#[test]
fn a_missing_plugin_is_reported_and_skipped() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let unknown = modifier(&mut e, "acme.swirl", 0, 10);
    connect(&mut e, &layer, &unknown);
    let frame = compile(&mut c, &e, 0);
    assert_eq!(reds(&frame), [1.0]);
    assert!(frame.problems[0].message.contains("acme.swirl@1 is not installed"));
}

#[test]
fn colors_come_from_the_model_and_are_premultiplied() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let (model, color) = (Id::new("cm"), Id::new("k"));
    let mut line = stroke(0.0);
    line.color = Color::Named { model: model.clone(), color: color.clone() };
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 0, line, false));
    let frame = compile(&mut c, &e, 0);
    assert_eq!((frame.shapes[1].color, frame.problems.len()), ([1.0, 0.0, 1.0, 1.0], 1));
    let named = NamedColor::new("x", [8.0, 1.0, 0.0, 0.5]);
    let models = [(model, ColorModel { colors: [(color, named)].into(), ..ColorModel::new("m") })].into();
    let frame = c.compile(e.scene(), &models, 0);
    assert_eq!((frame.shapes[1].color, frame.problems.len()), ([4.0, 0.5, 0.0, 0.5], 0));
}

#[test]
fn a_damaged_scene_with_a_loop_does_not_hang() {
    let (mut e, mut c) = (editor(), compiler());
    let a = modifier(&mut e, "core.transform", 0, 10);
    let mut scene = e.scene().clone();
    for (from, to) in [(&a, &a), (&Id::root(), &a), (&Id::root(), &Id::root())] {
        let wire = Wire { from: from.clone(), to: to.clone(), output: "image".into(), socket: "image".into(), automatic: false, extra: vec![] };
        Arc::make_mut(&mut scene.wires).insert(Id::new("w"), wire.into());
    }
    c.prepare(&scene);
    let frame = c.compile(&scene, &BTreeMap::new(), 0);
    assert!(frame.problems.iter().any(|p| p.message.contains("loop")));
}

#[test]
fn converted_curves_stay_close_and_join_exactly() {
    let p = |x, y, hx: f32, hy: f32| PathPoint { position: [x, y], handle_in: [-hx, -hy], handle_out: [hx, hy] };
    let path = [p(0.1, 0.2, 300.0, -200.0), p(500.0, 80.0, -90.0, 400.0), p(40.0, 700.0, 0.0, 0.0)];
    let color = stroke(0.0).color;
    let fill = Shape::fill(&[path.to_vec()], &color).unwrap();
    assert_eq!(fill.kind, Kind::Fill);
    for c in &fill.curves {
        assert!((c[1] <= c[3] && c[3] <= c[5]) || (c[1] >= c[3] && c[3] >= c[5]), "{c:?} rises and falls");
    }
    // Every join is shared bit for bit, so no sample can slip between curves.
    let ends: Vec<_> = fill.curves.iter().map(|c| [c[4], c[5]]).collect();
    let level = |y: f32| fill.curves.iter().filter(|c| c[1] == y || c[5] == y).count();
    assert!(fill.curves.iter().all(|c| ends.contains(&[c[0], c[1]]) || level(c[1]) >= 2));

    let points = path.map(|path| StrokePoint { path, width: 3.0 }).to_vec();
    let line = Shape::stroke(&Stroke { id: Id::new("s"), color, points, pencil: None, brush: vec![], extra: vec![] }).unwrap();
    let near = |x: f64, y: f64| {
        let samples = line.curves.iter().flat_map(|c| (0..=400).map(move |i| (c.map(f64::from), f64::from(i) / 400.0)));
        let distance = samples.map(|(c, t)| {
            let at = |k: usize| (1.0 - t) * (1.0 - t) * c[k] + 2.0 * t * (1.0 - t) * c[k + 2] + t * t * c[k + 4];
            (at(0) - x).hypot(at(1) - y)
        });
        distance.fold(f64::MAX, f64::min)
    };
    for i in 0..=100 {
        // The first segment, evaluated directly.
        let (t, u) = (f64::from(i) / 100.0, 1.0 - f64::from(i) / 100.0);
        let bez = |a: f64, b: f64, c: f64, d: f64| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
        let (x, y) = (bez(0.1, 300.1, 590.0, 500.0), bez(0.2, -199.8, -320.0, 80.0));
        assert!(near(x, y) < 0.05, "{x}, {y} is {} away", near(x, y));
    }
}

#[test]
fn a_live_stroke_looks_like_a_finished_one_and_needs_no_new_shader() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    drawing(&mut e, &Id::root(), 5.0);
    let transform = modifier(&mut e, "core.transform", 3, 4);
    connect(&mut e, &layer, &transform);
    c.prepare(e.scene());
    let version = c.program_count();
    assert_eq!(version, 2);
    // The drawing takes the place of the transform's row, which is in front.
    for (frame, order) in [(0, [2.0, 1.0, 5.0]), (4, [2.0, 1.0, 5.0])] {
        let cel = e.scene().cel_at(&layer, frame).unwrap().clone();
        let live = c.compile_live(e.scene(), &BTreeMap::new(), frame, &cel, &stroke(2.0));
        assert_eq!((live.layers.len(), reds(&live)), (2, order.to_vec()));
    }
    assert_eq!(c.program_count(), version);
}

#[test]
fn points_map_through_every_node_to_the_drawing() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let loose = drawing(&mut e, &Id::root(), 1.0);
    let mut transform = |params: &[(&str, i64)]| {
        let layer = run(&mut e, |s| cmd::add_layer(s, &Id::root(), "modifier"));
        let mut node = Node::new("core.transform");
        node.params = params.iter().map(|(name, n)| (name.to_string(), json::Value::int(*n))).collect();
        run(&mut e, |s| cmd::add_node(s, &layer, node, 0, 5));
        layer
    };
    let turn = transform(&[("rotation", 90), ("pivotX", 10)]);
    let scale = transform(&[("scaleX", 2), ("y", 7)]);
    let nothing = transform(&[("scaleX", 0)]);
    connect(&mut e, &layer, &turn);
    connect(&mut e, &turn, &scale);
    let map = |c: &mut Compiler, e: &Editor, layer, frame, p| {
        let route = c.route(e.scene(), layer, frame)?;
        c.to_drawing(&route, p).map_err(|(why, node)| format!("{why:?} {node}"))
    };
    // (12, 0) turns to (10, 2), then scales and moves to (20, 9).
    let [x, y] = map(&mut c, &e, &layer, 0, [20.0, 9.0]).unwrap();
    assert!((x - 12.0).abs() < 1e-4 && y.abs() < 1e-4, "{x} {y}");
    let route = c.route(e.scene(), &layer, 0).unwrap();
    let [x, y] = c.to_picture(&route, [12.0, 0.0]).unwrap();
    assert!((x - 20.0).abs() < 1e-4 && (y - 9.0).abs() < 1e-4, "{x} {y}");
    // The modifiers have ended by frame 6.
    assert_eq!(map(&mut c, &e, &layer, 6, [20.0, 9.0]), Ok([20.0, 9.0]));
    // An empty frame can still be drawn on.
    assert_eq!(map(&mut c, &e, &loose, 20, [1.0, 2.0]), Ok([1.0, 2.0]));
    connect(&mut e, &scale, &nothing);
    assert_eq!(map(&mut c, &e, &layer, 0, [1.0, 1.0]), Err("Outside core.transform".into()));
    let wire = e.scene().wires.iter().find(|(_, w)| w.from == on(&e, &loose)).unwrap().0.clone();
    e.apply(Transaction::new("cut", vec![Edit::Wire(wire, None)])).unwrap();
    assert!(map(&mut c, &e, &loose, 0, [1.0, 1.0]).unwrap_err().contains("connected"));
}

#[test]
fn a_plugin_that_never_maps_points_is_named() {
    let mut registry = Registry::builtin();
    let kernel = "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return input_image(-p, ctx); }";
    registry.add(Box::new(Plugin(kernel, Role::PerLayer, &[]))).unwrap();
    let (mut e, c) = (editor(), Compiler::new(registry));
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let plugin = modifier(&mut e, "acme.test", 0, 10);
    connect(&mut e, &layer, &plugin);
    let route = c.route(e.scene(), &layer, 0).unwrap();
    assert_eq!(c.to_drawing(&route, [0.0; 2]), Err((MapResult::Unsupported, "acme.test")));
}

/// An effect in the graph, without a row on the timeline.
fn effect(e: &mut Editor, group: &Id, kind: &str, input: &Id) -> Id {
    let mut node = Node::new(kind);
    node.params = vec![("x".into(), json::Value::int(3)), ("opacity".into(), json::Value::float(0.5))];
    let id = run(e, |s| cmd::add_graph_node(s, group, node, [0.0; 2]));
    connect(e, input, &id);
    id
}

#[test]
fn an_effect_without_a_row_keeps_its_inputs_place() {
    let (mut e, mut c) = (editor(), compiler());
    let back = drawing(&mut e, &Id::root(), 1.0);
    let middle = drawing(&mut e, &Id::root(), 2.0);
    let front = drawing(&mut e, &Id::root(), 3.0);
    let first = effect(&mut e, &Id::root(), "core.transform", &middle);
    effect(&mut e, &Id::root(), "core.opacity", &first);
    assert_eq!(reds(&compile(&mut c, &e, 0)), [3.0, 2.0, 1.0]);
    // Cutting an automatic wire takes a row out of the picture.
    let wire = |e: &Editor, from: &Id| e.scene().wires.iter().find(|(_, w)| w.from == *from).unwrap().0.clone();
    let w = wire(&e, &on(&e, &front));
    act(&mut e, |s| cmd::disconnect(s, &w));
    assert_eq!(reds(&compile(&mut c, &e, 0)), [2.0, 1.0]);
    // Deleting an effect with and without reconnecting.
    for reconnect in [true, false] {
        act(&mut e, |s| cmd::remove_items(s, std::slice::from_ref(&first), reconnect));
        let to = &e.scene().wires[&wire(&e, &on(&e, &middle))].to;
        assert_eq!(cmd::is_composite(e.scene(), to), !reconnect);
        e.undo();
    }
    act(&mut e, |s| cmd::remove_items(s, &[back], false));
    assert_eq!(reds(&compile(&mut c, &e, 0)), [2.0]);
}

#[test]
fn keyframes_change_values_without_changing_the_shader() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let fade = modifier(&mut e, "core.opacity", 2, 8);
    connect(&mut e, &layer, &fade);
    let node = e.scene().blocks[&e.scene().layers[&fade].blocks[0]].places.clone();
    act(&mut e, |s| cmd::add_keys(s, &node, &[("opacity", 0.0)], 0));
    act(&mut e, |s| cmd::add_keys(s, &node, &[("opacity", 1.0)], 4));
    c.prepare(e.scene());
    let version = c.program_count();
    // The block starts on frame 2, and its keys count from there.
    for (frame, value) in [(2, 0.0), (4, 0.5), (6, 1.0), (9, 1.0)] {
        let shown = compile(&mut c, &e, frame);
        assert_eq!(f32::from_bits(shown.params[shown.slots[0] as usize]), value);
        assert_eq!(c.number(&Use::new(e.scene()), &e.scene().effect_at(&fade, frame).unwrap(), "opacity", 9.0), value);
    }
    assert_eq!(c.program_count(), version);
    assert!(e.scene().effect_at(&fade, 1).is_none() && e.scene().effect_at(&layer, 2).is_none());
}

#[test]
fn a_transforms_handles_follow_the_pointer() {
    let (mut e, c) = (editor(), compiler());
    let layer = modifier(&mut e, "core.transform", 0, 10);
    let node = e.scene().blocks[&e.scene().layers[&layer].blocks[0]].places.clone();
    let start = [("x", 30.0), ("y", -20.0), ("rotation", 400.0), ("scaleX", 2.0), ("scaleY", 0.5), ("pivotX", 100.0), ("pivotY", 50.0)];
    act(&mut e, |s| cmd::set_values(s, &node, &start, Some(0)));
    let unit = 1.5;
    let handles = |e: &Editor| c.overlay(&Use { unit, ..Use::new(e.scene()) }, &e.scene().effect_at(&layer, 0).unwrap()).handles;
    assert_eq!((handles(&e).len(), handles(&e)[0].at), (3, [130.0, 30.0]));
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.01;
    for (handle, to) in [(0, [77.0, 12.0]), (2, [90.0, 150.0]), (1, [-40.0, 60.0])] {
        let values = c.drag(&Use { unit, ..Use::new(e.scene()) }, &e.scene().effect_at(&layer, 0).unwrap(), &Drag { handle, to, shift: false, ctrl: false });
        act(&mut e, |s| cmd::change_node(s, &node, &values.change, 0));
        let at = handles(&e)[handle].at;
        if handle == 1 {
            // It keeps its distance, but points the same way.
            let center = handles(&e)[0].at;
            let (a, b) = ([at[0] - center[0], at[1] - center[1]], [to[0] - center[0], to[1] - center[1]]);
            assert!((a[0] * b[1] - a[1] * b[0]).abs() < 1.0 && a[0] * b[0] + a[1] * b[1] > 0.0);
        } else {
            assert!(near(at, to), "{at:?} {to:?}");
        }
    }
    // Rotation goes on from where it was, and doesn't jump back a whole turn.
    let turned = c.number(&Use::new(e.scene()), &e.scene().effect_at(&layer, 0).unwrap(), "rotation", 0.0);
    assert!((220.0..=580.0).contains(&turned));
    // Moving the pivot leaves the picture alone.
    let mut picture = compiler();
    let drawn = drawing(&mut e, &Id::root(), 1.0);
    connect(&mut e, &drawn, &layer);
    let corner = |c: &mut Compiler, e: &Editor| {
        let route = c.route(e.scene(), &drawn, 0).unwrap();
        c.to_picture(&route, [10.0, 0.0]).unwrap()
    };
    let before = corner(&mut picture, &e);
    let values = c.drag(&Use { unit, ..Use::new(e.scene()) }, &e.scene().effect_at(&layer, 0).unwrap(), &Drag { handle: 0, to: [10.0, 5.0], shift: false, ctrl: true });
    act(&mut e, |s| cmd::change_node(s, &node, &values.change, 0));
    assert!(near(corner(&mut picture, &e), before) && near(handles(&e)[0].at, [10.0, 5.0]));
}

#[test]
fn strokes_are_in_front_of_fills() {
    // The IDs are random, and must not decide the order.
    for _ in 0..30 {
        let mut e = editor();
        let layer = drawing(&mut e, &Id::root(), 1.0);
        let color = stroke(2.0).color;
        let contours = vec![[[0.0, 0.0], [9.0, 0.0], [0.0, 9.0]].map(|position| PathPoint { position, ..Default::default() }).to_vec()];
        act(&mut e, |s| cmd::add_fill(s, &layer, 0, Fill { id: Id::new("f"), color, contours, extra: vec![] }));
        assert_eq!(reds(&compile(&mut compiler(), &e, 0)), [1.0, 2.0]);
    }
}

#[test]
fn bypassing_hides_drawings_and_skips_effects() {
    let (mut e, mut c) = (editor(), compiler());
    let a = drawing(&mut e, &Id::root(), 1.0);
    let group = run(&mut e, |s| cmd::add_group(s, &Id::root(), "group"));
    drawing(&mut e, &group, 2.0);
    let lean = modifier(&mut e, "core.transform", 0, 10);
    connect(&mut e, &a, &lean);
    let fade = effect(&mut e, &Id::root(), "core.opacity", &lean);
    let mut slots = |bypassed: &[&Id]| {
        c.set_bypassed(bypassed.iter().map(|id| (*id).clone()).collect());
        let frame = compile(&mut c, &e, 0);
        (reds(&frame), frame.slots.len())
    };
    // Two nodes for each drawing, and one for each effect.
    assert_eq!(slots(&[]).1, 6);
    assert_eq!(slots(&[&fade]).1, 5);
    assert_eq!(slots(&[&fade, &lean]).1, 4);
    assert_eq!(slots(&[&group]).0, [1.0]);
    assert_eq!(slots(&[&a]).0, [2.0]);
    assert!(c.route(e.scene(), &a, 0).is_err());
    c.set_bypassed([lean].into());
    let route = c.route(e.scene(), &a, 0).unwrap();
    assert_eq!(c.to_drawing(&route, [7.0, 7.0]), Ok([7.0, 7.0]));
}

#[test]
fn nodes_can_be_added_between_a_drawings_strokes_and_its_output() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let inner = e.scene().blocks.values().next().unwrap().places.clone();
    let strokes = e.scene().groups[&inner].nodes[0].clone();
    effect(&mut e, &inner, "core.transform", &strokes);
    let frame = compile(&mut c, &e, 0);
    assert_eq!((reds(&frame), frame.slots.len()), (vec![1.0], 3));
    let route = c.route(e.scene(), &layer, 0).unwrap();
    assert_eq!(c.to_drawing(&route, [7.0, 7.0]), Ok([4.0, 7.0]));
}

#[test]
fn grouping_and_ungrouping_keep_the_picture() {
    let mut seed = 3u64;
    let mut random = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    let (mut grouped, mut crossing) = (0, 0);
    for _ in 0..300 {
        let (mut e, mut c) = (editor(), compiler());
        for i in 0..5 {
            let row = if random(4) == 0 { modifier(&mut e, "core.transform", 0, 10) } else { drawing(&mut e, &Id::root(), i as f32 + 1.0) };
            let z = random(3) as i32;
            act(&mut e, |s| cmd::set_depth(s, &row, z));
        }
        for _ in 0..4 {
            let node = Node::new(["core.transform", "core.opacity"][random(2)]);
            run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), node, [0.0; 2]));
        }
        let root = e.scene().groups[&Id::root()].clone();
        let all: Vec<Id> = root.rows.iter().chain(&root.nodes).cloned().collect();
        for _ in 0..random(10) {
            // Loops and repeats are refused.
            let t = cmd::connect(e.scene(), &all[random(all.len())], &all[random(all.len())], "image");
            let _ = e.apply(t);
        }
        // Some rows next to each other, and nodes that only they feed.
        let from = random(5);
        let mut chosen: Vec<Id> = root.rows[from..from + 1 + random(5 - from)].to_vec();
        for node in &root.nodes {
            let mut above = vec![node.clone()];
            let mut i = 0;
            while i < above.len() {
                let at = above[i].clone();
                above.extend(e.scene().wires.values().filter(|w| w.to == at).map(|w| w.from.clone()));
                i += 1;
            }
            let row = |id: &Id| e.scene().layer_of(id).unwrap_or(id).clone();
            if above.iter().all(|id| chosen.contains(&row(id)) || root.nodes.contains(id)) && above.len() > 1 {
                chosen.push(node.clone());
            }
        }
        let before = (without_shader(&mut c, &e, 0), e.scene().clone());
        let (t, group) = cmd::group_items(e.scene(), &chosen, "group").unwrap();
        if e.apply(t).is_err() {
            continue;
        }
        grouped += 1;
        // Where one of the rows feeds something outside, that may belong between
        // the others. Then the order can change, but nothing goes missing.
        let row = |id: &Id| e.scene().layer_of(id).unwrap_or(id).clone();
        let crosses = e.scene().wires.values().any(|w| chosen.contains(&row(&w.from)) && !chosen.contains(&row(&w.to)) && w.to != group);
        crossing += usize::from(crosses);
        let same = |now: Frame| {
            if !crosses {
                return assert_eq!(now, before.0);
            }
            let sorted = |f: &Frame| {
                let mut reds = reds(f);
                reds.sort_by(f32::total_cmp);
                reds
            };
            assert_eq!(sorted(&now), sorted(&before.0));
        };
        same(without_shader(&mut c, &e, 0));
        act(&mut e, |s| cmd::set_depth(s, &group, 1));
        let raised = without_shader(&mut c, &e, 0);
        act(&mut e, |s| cmd::set_depth(s, &group, 0));
        assert_eq!(raised.layers.len(), before.0.layers.len());
        let inside = run(&mut e, |s| cmd::ungroup(s, &group).map(|(t, ids)| (t, ids[0].clone())));
        assert!(chosen.contains(e.scene().layer_of(&inside).unwrap_or(&inside)));
        assert_eq!(without_shader(&mut c, &e, 0), before.0);
        // A composite can be left out if another one does the same.
        chosen.retain(|id| cmd::parent(e.scene(), id).is_some());
        // The copies show the same as the originals, whatever they are joined to.
        let (t, copies) = cmd::duplicate(e.scene(), &chosen).unwrap();
        assert_eq!(copies.len(), chosen.len());
        e.apply(t).unwrap();
        for _ in 0..5 {
            e.undo();
        }
        assert_eq!(*e.scene(), before.1);
    }
    assert!(grouped > 200 && crossing > 10, "{grouped} {crossing}");
}

#[test]
fn an_effect_with_nothing_to_do_never_shows_a_drawing_twice() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let block = e.scene().layers[&layer].blocks[0].clone();
    act(&mut e, |s| cmd::resize_block(s, &block, 40));
    // Two effects that share a layer change the same drawing, one after the other.
    let effects = modifier(&mut e, "core.opacity", 5, 5);
    connect(&mut e, &layer, &effects);
    run(&mut e, |s| cmd::add_node(s, &effects, Node::new("core.transform"), 20, 5));
    let ways = |c: &mut Compiler, e: &Editor| [0, 7, 15, 22, 30].map(|f| {
        let frame = compile(c, e, f);
        let steps = |f: i32| format!("{:?}", c.route(e.scene(), &layer, f).unwrap()).matches("Step").count();
        (reds(&frame).len(), steps(f) == steps(0))
    });
    let plain = [(1, true), (1, false), (1, true), (1, false), (1, true)];
    assert_eq!(ways(&mut c, &e), plain);
    // The same if they are on two layers.
    let other = run(&mut e, |s| cmd::add_layer(s, &Id::root(), "other"));
    let block = e.scene().layers[&effects].blocks[1].clone();
    act(&mut e, |s| cmd::move_blocks(s, &[(block, 20, other)]));
    assert_eq!(ways(&mut c, &e), plain);
    // Another drawing through the second one shows all the time.
    let second = drawing(&mut e, &Id::root(), 2.0);
    let turn = e.scene().nodes.iter().find(|(_, n)| n.kind == "core.transform").unwrap().0.clone();
    connect(&mut e, &second, &turn);
    assert_eq!([0, 7].map(|f| reds(&compile(&mut c, &e, f)).len()), [2, 2]);
}

struct Plugin(&'static str, Role, &'static [(&'static str, GpuType)]);
impl NodeType for Plugin {
    fn id(&self) -> &str {
        "acme.test"
    }
    fn role(&self) -> Role {
        self.1
    }
    fn params(&self) -> &[(&str, GpuType)] {
        self.2
    }
    fn evaluate(&self, _: &Eval) -> Vec<GpuValue> {
        vec![]
    }
    fn kernel(&self) -> &str {
        self.0
    }
}

#[test]
fn unusable_plugins_are_rejected_when_added() {
    const OK: &str = "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(1.0); }";
    let add = |kernel, params| Registry::empty().add(Box::new(Plugin(kernel, Role::Source, params)));
    assert_eq!(add(OK, &[]), Ok(()));
    let bad = [
        ("", "no `sample`"),
        ("fn sample(p: vec3f, ctx: Ctx) -> vec4f { return vec4f(1.0); }", "must be declared"),
        ("fn sample(p: vec2f, ctx: Ctx) -> vec4f { return studio_output[0]; }", "reserved"),
        ("fn sample(p: vec2f, ctx: Ctx) -> vec4f { return input_image(p, ctx); }", "no input"),
        ("@group(0) @binding(0) var<storage> x: f32;", "attributes"),
        ("var<private> x: f32; fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(x); }", "not allowed"),
        ("fn f() -> f32 { return params.x; } fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(f()); }", "inside `sample`"),
        ("fn Ctx() {} fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(1.0); }", "already defined"),
        ("fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(1.0);", "not closed"),
        ("/* fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(1.0); }", "not closed"),
        ("fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(1.0); } }", "not allowed"),
    ];
    for (kernel, why) in bad {
        let error = add(kernel, &[]).unwrap_err();
        assert!(error.contains(why), "{kernel}\n{error}");
    }
    for name in ["target", "Bad", "a b", "", "studio_x", "x: f32, y"] {
        let params: &'static [(&str, GpuType)] = Box::leak(Box::new([(name, GpuType::Float)]));
        assert!(add(OK, params).is_err(), "{name}");
    }
    let mut twice = Registry::empty();
    twice.add(Box::new(Plugin(OK, Role::Source, &[]))).unwrap();
    assert!(twice.add(Box::new(Plugin(OK, Role::Source, &[]))).is_err());
}

#[test]
fn a_plugin_returning_the_wrong_values_is_skipped() {
    let mut registry = Registry::builtin();
    let kernel = "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return input_image(p, ctx) * params.x; }";
    registry.add(Box::new(Plugin(kernel, Role::PerLayer, &[("x", GpuType::Float)]))).unwrap();
    let (mut e, mut c) = (editor(), Compiler::new(registry));
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let plugin = modifier(&mut e, "acme.test", 0, 10);
    connect(&mut e, &layer, &plugin);
    let frame = compile(&mut c, &e, 0);
    assert_eq!((frame.slots.len(), frame.problems.len()), (2, 1));
}

/// A plugin that works until something is being drawn.
struct Careless;
impl NodeType for Careless {
    fn id(&self) -> &str {
        "acme.careless"
    }
    fn role(&self) -> Role {
        Role::Source
    }
    fn params(&self) -> &[(&str, GpuType)] {
        &[("a", GpuType::Shapes), ("b", GpuType::Shapes)]
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let strokes = GpuValue::Shapes(eval.strokes());
        if eval.strokes().shapes().is_empty() { vec![strokes; 2] } else { vec![strokes] }
    }
    fn kernel(&self) -> &str {
        "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(0.0); }"
    }
}

#[test]
fn wrong_values_for_a_stroke_being_drawn_are_reported() {
    let mut registry = Registry::builtin();
    registry.add(Box::new(Careless)).unwrap();
    let (mut e, mut c) = (editor(), Compiler::new(registry));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    let group = on(&e, &layer);
    run(&mut e, |s| cmd::add_part(s, &group, Node::new("acme.careless")));
    let cel = e.scene().cel_at(&layer, 0).unwrap().clone();
    let wrong = |f: &Frame| f.problems.iter().filter(|p| p.message.contains("wrong values")).count();
    let before = compile(&mut c, &e, 0);
    let live = c.compile_live(e.scene(), &BTreeMap::new(), 0, &cel, &stroke(1.0));
    // Everything else still shows, and so does the stroke.
    assert_eq!((wrong(&before), wrong(&live)), (0, 1));
    assert_eq!((live.layers.len(), reds(&live)), (before.layers.len(), vec![1.0]));
}

/// A plugin with these outputs, that gives a point for each of them.
struct Outputs(&'static [Socket]);
impl NodeType for Outputs {
    fn id(&self) -> &str {
        "acme.outputs"
    }
    fn role(&self) -> Role {
        Role::Value
    }
    fn outputs(&self) -> &[Socket] {
        self.0
    }
    fn output(&self, _: &Eval, _: &str) -> Option<Data> {
        Some(Data::Point([1.0, 2.0]))
    }
}

#[test]
fn an_output_of_the_wrong_type_is_reported_each_time() {
    let mut registry = Registry::builtin();
    registry.add(Box::new(Outputs(const { &[Socket::new("n", "N", ValueType::Number)] }))).unwrap();
    let (mut e, mut c) = (editor(), Compiler::new(registry));
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let effect = modifier(&mut e, "core.transform", 0, 10);
    connect(&mut e, &layer, &effect);
    let value = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new("acme.outputs"), [0.0; 2]));
    let effect = on(&e, &effect);
    act(&mut e, |s| cmd::connect_value(s, &value, "n", &effect, "x"));
    for _ in 0..2 {
        let problems = compile(&mut c, &e, 0).problems;
        assert_eq!(problems, [Problem::new(&value, "acme.outputs returned a point for \"n\", which is a number")]);
    }
    let on_it = e.scene().effect_at(&value, 0).unwrap();
    assert_eq!(c.output(&Use::new(e.scene()), &on_it, "n"), None);
}

#[test]
fn outputs_need_names_of_their_own() {
    let add = |outputs| Registry::empty().add(Box::new(Outputs(outputs)));
    let one = Socket::new("a", "A", ValueType::Point);
    assert_eq!(add(Box::leak(Box::new([one, Socket { name: "b", ..one }]))), Ok(()));
    assert!(add(Box::leak(Box::new([one, Socket { label: "Again", ..one }]))).unwrap_err().contains("two outputs"));
    // That is the picture.
    assert!(add(Box::leak(Box::new([Socket { name: "image", ..one }]))).is_err());
}

#[test]
fn what_is_wrong_with_an_input_is_reported_each_time() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let mut follow = Node::new("core.followPeg");
    follow.params.push(("peg".into(), cmd::peg_reference(&layer, "nothing")));
    let follow = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), follow, [0.0; 2]));
    connect(&mut e, &layer, &follow);
    let problems = |c: &mut Compiler| compile(c, &e, 0).problems;
    // The interface may have asked first.
    let effect = e.scene().effect_at(&follow, 0).unwrap();
    assert_eq!(c.input(&Use::new(e.scene()), &effect, "peg"), None);
    let first = problems(&mut c);
    assert!(first.len() == 1 && first[0].message.contains("no peg called \"nothing\""), "{first:?}");
    assert_eq!(problems(&mut c), first);
}

#[test]
fn renaming_keeps_operators_and_struct_members() {
    const KERNEL: &str = "
        struct time { p: f32, helper: vec2<f32>, }
        fn helper(p: f32) -> f32 { let helper = p; return helper; }
        fn sample(p: vec2f, ctx: Ctx) -> vec4f { // helper
            let t = time(1.0, vec2<f32>(1.5e-3));
            let ok = 1<2 && 3>=2 && (4u>>1u) != 1u;
            return vec4f(helper(t.helper.x), ctx.time, f32(ok), 1);
        }";
    let mut registry = Registry::builtin();
    let number = format!("studio_k{}_", registry.types().count());
    registry.add(Box::new(Plugin(KERNEL, Role::Source, &[]))).unwrap();
    let (mut e, mut c) = (editor(), Compiler::new(registry));
    modifier(&mut e, "acme.test", 0, 10);
    compile(&mut c, &e, 0);
    let shader = c.shader().replace(&number, "studio_k9_");
    for expected in [
        "struct studio_k9_time {\np: f32, helper: vec2<f32>, }",
        "fn studio_k9_helper(p: f32) -> f32 {\nlet studio_k9_helper = p;\nreturn studio_k9_helper;",
        "let t = studio_k9_time(1.0, vec2<f32>(1.5e-3));",
        "let ok = 1<2 && 3>=2 && (4u>>1u) != 1u;",
        "vec4f(studio_k9_helper(t.helper.x), ctx.time, f32(ok), 1)",
    ] {
        assert!(shader.contains(expected), "missing: {expected}\n{shader}");
    }
}

/// A shader that only grows takes the graphics driver longer with every edit.
#[test]
fn chains_that_are_no_longer_used_leave_the_shader() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let mut last = layer.clone();
    for kind in ["core.transform", "core.opacity", "core.boil"] {
        let next = modifier(&mut e, kind, 0, 48);
        connect(&mut e, &last, &next);
        last = next;
        c.prepare(e.scene());
        assert_eq!(c.program_count(), 1, "{kind}");
    }
    // Undoing gives the shader from before, so a built one can be used again.
    let shader = c.shader();
    e.undo();
    c.prepare(e.scene());
    e.redo();
    c.prepare(e.scene());
    assert_eq!(c.shader(), shader);
}

fn with_sketch(e: &mut Editor, red: f32, sketch: f32) -> Id {
    let layer = drawing(e, &Id::root(), red);
    let group = e.scene().placed_on(&layer)[0].clone();
    let node = run(e, |s| cmd::add_part(s, &group, Node { params: vec![(cmd::SKETCH.into(), json::Value::Bool(true))], ..Node::new(cmd::STROKE) }));
    let own = e.scene().nodes[&node].own.clone();
    let cel = e.scene().cel_at(&layer, 0).unwrap().clone();
    act(e, |s| cmd::draw(s, &cel, own.as_deref(), "Draw", Art { strokes: vec![Stroke { pencil: Some(8.0), ..stroke(sketch) }], ..Art::default() }));
    node
}

#[test]
fn sketches_only_show_in_the_editor_and_can_be_hidden() {
    let (mut e, mut c) = (editor(), compiler());
    let node = with_sketch(&mut e, 0.25, 0.5);
    assert_eq!(reds(&compile(&mut c, &e, 0)), [0.25]);
    c.set_editing(BTreeMap::new());
    let frame = compile(&mut c, &e, 0);
    // Behind the lines, with a width of its own.
    assert_eq!(reds(&frame), [0.25, 0.5]);
    let pencil = frame.shapes[1];
    assert_eq!(pencil.kind, Kind::Brush);
    assert_eq!(frame.areas[0].min, [-4.0, -4.0]);
    let options = c.registry().view_options();
    let sketches = options.iter().find(|o| o.label == "Sketches").unwrap();
    c.set_editing([(sketches.name.to_string(), false)].into());
    assert_eq!(reds(&compile(&mut c, &e, 0)), [0.25]);
    assert_eq!(compile(&mut c, &e, 0).problems, []);

    // Another node that shows its strokes leaves them out of finished pictures, too.
    let group = cmd::parent(e.scene(), &node).unwrap();
    let on = run(&mut e, |s| cmd::add_graph_node(s, &group, Node::new("core.drawOn"), None));
    let mix = cmd::composite(e.scene(), &group).unwrap();
    act(&mut e, |s| cmd::connect_value(s, &node, cmd::STROKES, &on, cmd::STROKES));
    act(&mut e, |s| Ok(cmd::connect(s, &on, &mix, IMAGE)));
    c.set_editing(BTreeMap::new());
    assert_eq!(reds(&compile(&mut c, &e, 0)).len(), 2);
    assert_eq!(reds(&compile(&mut compiler(), &e, 0)), [0.25]);

    // Without the switch, it is a Brush like any other.
    act(&mut e, |s| cmd::remove_items(s, std::slice::from_ref(&on), false));
    act(&mut e, |s| cmd::set_param(s, &node, cmd::SKETCH, json::Value::Bool(false)));
    assert_eq!(reds(&compile(&mut compiler(), &e, 0)), [0.25, 0.5]);
}

/// The red and the opacity of each layer's stroke, front to back. A layer of this
/// frame has no opacity.
fn onion(c: &mut Compiler, e: &Editor, frame: i32) -> Vec<(f32, u32)> {
    let f = compile(c, e, frame);
    let shape = |l: &GpuLayer| {
        let first = f.params[f.slots[l.slot as usize] as usize] as usize;
        f.shapes[f.params[first + 1] as usize].color[0]
    };
    f.layers.iter().map(|l| (shape(l), l.tint >> 24)).collect()
}

#[test]
fn other_frames_show_behind_their_own_layer() {
    let (mut e, mut c) = (editor(), compiler());
    let back = drawing(&mut e, &Id::root(), 0.1);
    let front = drawing(&mut e, &Id::root(), 0.2);
    // New drawings on frames 3 and 6.
    for (layer, frame, red) in [(&back, 3, 0.3), (&front, 3, 0.4), (&front, 6, 0.6)] {
        act(&mut e, |s| cmd::draw_stroke(s, layer, frame, stroke(red), true));
    }
    let ghost = |frame, opacity: f32| Ghost { frame, tint: [1.0, 0.0, 0.0, opacity / 255.0] };
    let all = Onion { ghosts: vec![ghost(2, 100.0), ghost(6, 90.0), ghost(1, 50.0)], only: None };
    c.set_onion(Some(all.clone()));
    // Frame 1 is the same as frame 2, and the back layer is the same on frame 6.
    assert_eq!(onion(&mut c, &e, 4), [(0.4, 0), (0.2, 100), (0.6, 90), (0.3, 0), (0.1, 100)]);

    let only = |c: &mut Compiler, row: &Id| c.set_onion(Some(Onion { only: Some(row.clone()), ..all.clone() }));
    let ghosts = |c: &mut Compiler, e: &Editor| onion(c, e, 4).into_iter().filter(|s| s.1 > 0).map(|s| s.0).collect::<Vec<_>>();
    only(&mut c, &back);
    assert_eq!(ghosts(&mut c, &e), [0.1]);
    only(&mut c, &front);
    assert_eq!(ghosts(&mut c, &e), [0.2, 0.6]);
    act(&mut e, |s| cmd::set_onion_skin(s, &front, false));
    assert_eq!(ghosts(&mut c, &e), []);
    c.set_onion(None);
    assert!(compile(&mut c, &e, 4).layers.iter().all(|l| l.tint == 0));
}

/// Puts a Hold right after something, with markers. Returns the node.
fn hold(e: &mut Editor, from: &Id, markers: &[(i32, f32)]) -> Id {
    let id = run(e, |s| cmd::add_graph_node(s, &Id::root(), Node::new(cmd::HOLD), None));
    for (frame, stay) in markers {
        act(e, |s| cmd::add_keys(s, &id, &[(cmd::HOLD_FOR, *stay)], *frame));
    }
    act(e, |s| cmd::apply(s, &id, from));
    id
}
/// A layer with another drawing on each of its ten frames, whose red is the frame.
fn numbered(e: &mut Editor) -> Id {
    let layer = drawing(e, &Id::root(), 0.0);
    for frame in 1..10 {
        act(e, |s| cmd::draw_stroke(s, &layer, frame, stroke(frame as f32), true));
    }
    layer
}
/// A transform that moves by a number for each frame, right after something.
fn moving(e: &mut Editor, from: &Id, by: f32) -> Id {
    let id = run(e, |s| cmd::add_graph_node(s, &Id::root(), Node::new("core.transform"), None));
    for frame in [0, 40] {
        act(e, |s| cmd::add_keys(s, &id, &[("x", frame as f32 * by)], frame));
    }
    act(e, |s| cmd::set_ease(s, &[(id.clone(), 0)], None, Ease::Sharp));
    act(e, |s| cmd::apply(s, &id, from));
    id
}
/// The red of the drawing that a tool would change on a frame.
fn edited(c: &Compiler, e: &Editor, layer: &Id, frame: i32) -> Option<f32> {
    let cel = e.scene().cel_at(layer, c.shown_frame(e.scene(), layer, frame))?;
    let Color::Fixed { rgba, .. } = &e.scene().cels[cel].art.as_ref()?.strokes.last()?.color else { return None };
    Some(rgba[0])
}

#[test]
fn a_hold_keeps_pictures_from_its_markers_on() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = numbered(&mut e);
    let node = run(&mut e, |s| cmd::hold_all(s, &[(2, 3), (7, 1)]));
    let shown = |c: &mut Compiler, e: &Editor| -> Vec<f32> {
        (0..10).map(|f| { let frame = compile(c, e, f); assert_eq!(frame.problems, []); reds(&frame)[0] }).collect()
    };
    assert_eq!(shown(&mut c, &e), [0.0, 1.0, 2.0, 2.0, 2.0, 5.0, 5.0, 7.0, 8.0, 9.0]);
    assert_eq!((0..10).map(|f| edited(&c, &e, &layer, f).unwrap()).collect::<Vec<_>>(), shown(&mut c, &e));
    // Which pictures there are, for the onion skin.
    for of in [None, Some(&layer)] {
        let all = c.pictures(e.scene(), of);
        assert_eq!((0..10).map(|f| all.first(f)).collect::<Vec<_>>(), [0, 1, 2, 2, 2, 5, 5, 7, 8, 9]);
        assert_eq!([-3, -1, 0, 1, 2].map(|n| all.after(6, n)), [0, 2, 5, 7, 8]);
    }
    // The Hold itself, and what comes after it, are on the frame of the scene.
    assert_eq!([&node, &Id::root()].map(|id| c.shown_frame(e.scene(), id, 4)), [4, 4]);
    // Held pictures are the same, and need to be drawn once.
    let [a, b, other] = [2, 4, 5].map(|f| compile(&mut c, &e, f));
    assert!(a.is_same_picture(&b) && !b.is_same_picture(&other));
    // Without markers, it goes by its setting, and a marker leaves what is before it.
    act(&mut e, |s| cmd::remove_keys(s, &[(node.clone(), 2), (node.clone(), 7)], None));
    act(&mut e, |s| cmd::set_values(s, &node, &[(cmd::HOLD_FOR, 4.0)], None));
    assert_eq!(shown(&mut c, &e), [0.0, 0.0, 0.0, 0.0, 4.0, 4.0, 4.0, 4.0, 8.0, 8.0]);
    c.set_bypassed([node.clone()].into());
    assert_eq!((shown(&mut c, &e)[3], c.shown_frame(e.scene(), &layer, 3)), (3.0, 3));
}

#[test]
fn markers_never_slide_and_have_no_types() {
    let (mut e, mut c) = (editor(), compiler());
    e.set_catalog(Arc::new(c.registry().catalog()));
    numbered(&mut e);
    let node = run(&mut e, |s| cmd::hold_all(s, &[(0, 2)]));
    act(&mut e, |s| cmd::set_values(s, &node, &[(cmd::HOLD_FOR, 5.0)], Some(5)));
    act(&mut e, |s| cmd::set_ease(s, &[(node.clone(), 0)], None, Ease::Smooth));
    assert!(e.scene().nodes[&node].keys[cmd::HOLD_FOR].iter().all(|k| k.ease == Ease::Hold));
    assert_eq!((0..10).map(|f| reds(&compile(&mut c, &e, f))[0]).collect::<Vec<_>>(), [0.0, 0.0, 2.0, 2.0, 4.0, 5.0, 5.0, 5.0, 5.0, 5.0]);
}

#[test]
fn only_what_is_before_a_hold_is_held() {
    let (mut e, mut c) = (editor(), compiler());
    let (free, held) = (numbered(&mut e), numbered(&mut e));
    let twos = hold(&mut e, &held, &[(0, 2.0)]);
    for frame in 0..10 {
        assert_eq!(reds(&compile(&mut c, &e, frame)), [(frame / 2 * 2) as f32, frame as f32]);
        assert_eq!([&held, &free].map(|l| edited(&c, &e, l, frame).unwrap()), [(frame / 2 * 2) as f32, frame as f32]);
    }
    // Something can change on every frame, unless it is about the one that is held.
    assert_eq!([None, Some(&free), Some(&held)].map(|of| c.pictures(e.scene(), of).first(5)), [5, 5, 4]);
    // Another one after it asks it for the frame that it holds.
    let threes = hold(&mut e, &twos, &[(0, 3.0)]);
    let shown: Vec<f32> = (0..10).map(|f| reds(&compile(&mut c, &e, f))[0]).collect();
    assert_eq!(shown, [0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 6.0, 6.0, 6.0, 8.0]);
    assert_eq!((0..10).map(|f| edited(&c, &e, &held, f).unwrap()).collect::<Vec<_>>(), shown);
    assert_eq!([&twos, &threes].map(|id| c.shown_frame(e.scene(), id, 5)), [3, 5]);
}

#[test]
fn tools_go_by_the_frame_of_each_node_on_the_way() {
    // The drawing, a move of 1, a Hold, and a move of 100.
    let (mut e, mut c) = (editor(), compiler());
    let layer = numbered(&mut e);
    let before = moving(&mut e, &layer, 1.0);
    let held = hold(&mut e, &before, &[(1, 3.0)]);
    let after = moving(&mut e, &held, 100.0);
    for frame in 0..10 {
        let still = if frame == 0 { 0 } else { 1 + (frame - 1) / 3 * 3 };
        let at = |c: &Compiler, id: &Id| c.to_picture(&c.route(e.scene(), id, frame).unwrap(), [0.0; 2]).unwrap()[0];
        assert_eq!(at(&c, &layer), (still + frame * 100) as f32, "frame {frame}");
        assert_eq!(at(&c, &before), (frame * 100) as f32);
        assert_eq!([&layer, &before, &held, &after].map(|id| c.shown_frame(e.scene(), id, frame)), [still, still, frame, frame]);
        // The picture agrees: each transform has where it moves to as its last point.
        let params: Vec<f32> = compile(&mut c, &e, frame).params.iter().map(|n| f32::from_bits(*n)).collect();
        assert!(params.contains(&(still as f32)) && params.contains(&(frame as f32 * 100.0)));
    }
}

#[test]
fn a_held_frame_can_be_in_another_block() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = run(&mut e, |s| cmd::add_layer(s, &Id::root(), "layer"));
    for (start, red) in [(2, 1.0), (5, 2.0)] {
        let block = run(&mut e, |s| cmd::add_drawing(s, &layer, start));
        act(&mut e, |s| cmd::resize_block(s, &block, 3));
        act(&mut e, |s| cmd::draw_stroke(s, &layer, start, stroke(red), false));
    }
    // A layer stands for everything on it.
    hold(&mut e, &layer, &[(0, 3.0)]);
    // On threes, frames 3 to 5 show frame 3, and the first drawing isn't on frame 0.
    let shown: Vec<Option<f32>> = (0..9).map(|f| reds(&compile(&mut c, &e, f)).first().copied()).collect();
    assert_eq!((0..9).map(|f| edited(&c, &e, &layer, f)).collect::<Vec<_>>(), shown);
    assert_eq!(shown[..6], [None, None, None, Some(1.0), Some(1.0), Some(1.0)]);
}

#[test]
fn a_hold_with_a_block_only_works_there() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = numbered(&mut e);
    let effects = run(&mut e, |s| cmd::add_layer(s, &Id::root(), "hold"));
    let mut node = Node::new(cmd::HOLD);
    node.keys.insert(cmd::HOLD_FOR.into(), vec![Key::number(3, 3.0, Ease::Hold)]);
    // Its keyframes come with the frames of the scene.
    let block = run(&mut e, |s| cmd::add_effect(s, &effects, node, 3));
    let held = e.scene().blocks[&block].places.clone();
    act(&mut e, |s| cmd::move_blocks(s, &[(block.clone(), 3, effects.clone())]));
    act(&mut e, |s| cmd::resize_block(s, &block, 5));
    let local = e.scene().nodes[&held].keys[cmd::HOLD_FOR][0].frame;
    act(&mut e, |s| cmd::move_keys(s, &[(held.clone(), local)], -local, false));
    act(&mut e, |s| cmd::apply(s, &held, &layer));
    let shown: Vec<f32> = (0..10).map(|f| reds(&compile(&mut c, &e, f))[0]).collect();
    assert_eq!(shown, [0.0, 1.0, 2.0, 3.0, 3.0, 3.0, 6.0, 6.0, 8.0, 9.0]);
    assert_eq!((0..10).map(|f| edited(&c, &e, &layer, f).unwrap()).collect::<Vec<_>>(), shown);
}

#[test]
fn what_moves_by_itself_stands_still_before_a_hold() {
    let (mut e, mut c) = (editor(), compiler());
    drawing(&mut e, &Id::root(), 1.0);
    let noise = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new("core.clouds"), None));
    let composite = cmd::composite(e.scene(), &Id::root()).unwrap();
    connect(&mut e, &noise, &composite);
    assert!(!compile(&mut c, &e, 4).is_same_picture(&compile(&mut c, &e, 5)));
    hold(&mut e, &noise, &[(0, 2.0)]);
    assert!(compile(&mut c, &e, 4).is_same_picture(&compile(&mut c, &e, 5)));
    assert!(!compile(&mut c, &e, 5).is_same_picture(&compile(&mut c, &e, 6)));
}

#[test]
fn prepare_knows_when_held_pictures_change() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 1.0);
    drawing(&mut e, &Id::root(), 2.0);
    let fade = modifier(&mut e, "core.opacity", 4, 3);
    let (effect, drawn) = (on(&e, &fade), on(&e, &layer));
    act(&mut e, |s| cmd::apply(s, &effect, &drawn));
    run(&mut e, |s| cmd::hold_all(s, &[(0, 3)]));
    c.prepare(e.scene());
    let shader = c.shader();
    for frame in 0..12 {
        compile(&mut c, &e, frame);
    }
    assert!(c.shader() == shader);
}

#[test]
fn a_stroke_that_is_being_drawn_shows_in_the_node_that_it_is_for() {
    let (mut e, mut c) = (editor(), compiler());
    c.set_editing(BTreeMap::new());
    let sketch = with_sketch(&mut e, 1.0, 3.0);
    let plain = e.scene().nodes.iter().find(|(id, n)| n.kind == cmd::STROKE && **id != sketch).unwrap().0.clone();
    let cel = e.scene().cels.keys().next().unwrap().clone();
    let airbrush = Stroke { pencil: Some(9.0), brush: vec![("softness".into(), json::Value::float(80.0))], ..stroke(2.0) };
    let mut shows = |node: &Id, stroke: &Stroke| {
        c.set_tool(Some((node.clone(), "brush".into())));
        let live = c.compile_live(e.scene(), &BTreeMap::new(), 0, &cel, stroke);
        assert!(live.shapes.iter().any(|s| s.kind == Kind::Brush) && live.problems.is_empty(), "{:?}", live.problems);
        // Which list it is in shows in the picture: the sketch is behind the strokes.
        live.params
    };
    assert_ne!(shows(&plain, &airbrush), shows(&sketch, &airbrush));
    // Sketches from before they had brushes look like a brush without settings.
    let pencil = Stroke { pencil: Some(9.0), ..stroke(2.0) };
    shows(&sketch, &pencil);
}

/// A drawing with one stroke in some node's own art.
fn draw_in(e: &mut Editor, cel: &Id, node: &Id, x: f32) {
    let own = e.scene().nodes[node].own.clone();
    let art = Art { strokes: vec![stroke(x)], ..Art::default() };
    e.apply(cmd::draw(e.scene(), cel, own.as_deref(), "Draw", art).unwrap()).unwrap();
}

#[test]
fn every_brush_shows_its_own_strokes_wherever_it_is() {
    let (mut e, mut c) = (editor(), compiler());
    let shapes = |c: &mut Compiler, e: &Editor| {
        let frame = c.compile(e.scene(), &BTreeMap::new(), 0);
        assert_eq!(frame.problems, vec![], "{:?}", frame.problems);
        frame.shapes.len()
    };
    let layer = drawing(&mut e, &Id::root(), 1.0);
    let (cel, group) = (e.scene().cel_at(&layer, 0).unwrap().clone(), e.scene().placed_on(&layer)[0].clone());
    let one = shapes(&mut c, &e);
    let (t, brush) = cmd::add_part(e.scene(), &group, Node::new("core.stroke")).unwrap();
    e.apply(t).unwrap();
    assert_eq!(shapes(&mut c, &e), one, "the new one has nothing yet");
    draw_in(&mut e, &cel, &brush, 5.0);
    assert_eq!(shapes(&mut c, &e), one + 1);
    // Also in a group inside of the drawing.
    let (t, inner) = cmd::group_items(e.scene(), std::slice::from_ref(&brush), "g").unwrap();
    e.apply(t).unwrap();
    assert_eq!((shapes(&mut c, &e), cmd::parent(e.scene(), &brush)), (one + 1, Some(inner)));
    // And one beside the drawing, with a sketch that gets its timing from it.
    let (t, [_, alone]) = cmd::add_drawn_node(e.scene(), &Id::root(), "ink", 0, Node::new("core.stroke")).unwrap();
    e.apply(t).unwrap();
    let cel = e.scene().cel_at(e.scene().layer_of(&alone).unwrap(), 0).unwrap().clone();
    draw_in(&mut e, &cel, &alone, 9.0);
    assert_eq!(shapes(&mut c, &e), one + 2);
    let (t, second) = cmd::add_graph_node(e.scene(), &Id::root(), Node { own: Some("x".into()), ..Node::new("core.stroke") }, None).unwrap();
    e.apply(t).unwrap();
    e.apply(cmd::show(e.scene(), &second).unwrap()).unwrap();
    e.apply(cmd::connect_value(e.scene(), &alone, "timing", &second, "timing").unwrap()).unwrap();
    draw_in(&mut e, &cel, &second, 12.0);
    assert_eq!(shapes(&mut c, &e), one + 3);
    let frame = c.compile(e.scene(), &BTreeMap::new(), 1);
    assert_eq!(frame.shapes.len(), one + 1, "only the first one is longer than a frame");
    // Draw On shows the strokes instead of the Brush.
    let draw_on = Node { own: Some("y".into()), params: vec![("end".into(), studio_model::json::Value::float(50.0))], ..Node::new("core.drawOn") };
    let (t, draw_on) = cmd::add_graph_node(e.scene(), &Id::root(), draw_on, None).unwrap();
    e.apply(t).unwrap();
    e.apply(cmd::show(e.scene(), &draw_on).unwrap()).unwrap();
    assert_eq!(shapes(&mut c, &e), one + 3);
    e.apply(cmd::connect_value(e.scene(), &alone, "strokes", &draw_on, "strokes").unwrap()).unwrap();
    assert_eq!((shapes(&mut c, &e), e.scene().follows(&draw_on, 0).map(|f| f.0)), (one + 3, e.scene().layer_of(&alone)));
    // What is being drawn shows in the node that it is for.
    c.set_tool(Some((second.clone(), "brush".into())));
    let live = c.compile_live(e.scene(), &BTreeMap::new(), 0, &cel, &stroke(3.0));
    assert_eq!(live.shapes.len(), one + 4);
}

#[test]
fn an_effect_that_is_always_active_also_applies_beside_others_on_its_layer() {
    let kinds = ["core.opacity", "core.transform"];
    // Two effects that share a layer, and the same two after each other in the graph.
    let make = |shared: bool| {
        let mut e = editor();
        let layer = drawing(&mut e, &Id::root(), 1.0);
        act(&mut e, |s| cmd::resize_block(s, &s.layers[&layer].blocks[0], 40));
        let first = modifier(&mut e, kinds[0], 5, 5);
        connect(&mut e, &layer, &first);
        let one = on(&e, &first);
        let second = if shared { first.clone() } else { modifier(&mut e, kinds[1], 20, 5) };
        if shared {
            run(&mut e, |s| cmd::add_node(s, &first, Node::new(kinds[1]), 20, 5));
        } else {
            connect(&mut e, &one, &second);
        }
        act(&mut e, |s| cmd::set_depth(s, &first, 3));
        (e, layer, first, one)
    };
    let (mut e, layer, effects, one) = make(true);
    let (mut other, _, _, same) = make(false);
    let steps = |e: &Editor, frame: i32| {
        let mut c = compiler();
        let image = compile(&mut c, e, frame);
        (image.layers.len(), image.shapes.len(), c.program_count(), image.params)
    };
    // Each only works in its own block, until one is always active.
    assert_eq!([0, 7, 22].map(|f| steps(&e, f)), [0, 7, 22].map(|f| steps(&other, f)));
    let before = [0, 7, 22, 30].map(|f| steps(&e, f));
    act(&mut e, |s| cmd::set_always_active(s, &one, true));
    act(&mut other, |s| cmd::set_always_active(s, &same, true));
    let after = [0, 7, 22, 30].map(|f| steps(&e, f));
    assert_eq!(after, [0, 7, 22, 30].map(|f| steps(&other, f)));
    assert_eq!([0, 1, 2, 3].map(|i| before[i] == after[i]), [false, true, false, false]);
    // The drawing still shows once, and nothing is reported.
    assert!(after.iter().all(|a| (a.0, a.1) == (1, 1)));
    assert!(compile(&mut compiler(), &e, 22).problems.is_empty());
    assert_eq!(e.scene().effect_at(&one, 22).map(|e| e.frame), Some(17));

    // Without its block it goes on in the graph, before the one that stays.
    let block = e.scene().layers[&effects].blocks[0].clone();
    act(&mut e, |s| cmd::remove_block(s, &block));
    assert!(e.problems().is_empty() && e.scene().groups[&Id::root()].nodes.contains(&one));
    assert!(e.scene().wires.values().any(|w| w.from == on(&e, &layer) && w.to == one));
    assert_eq!([0, 7, 22, 30].map(|f| steps(&e, f)), after);
}

#[test]
fn layers_inside_a_drawing_show_with_it_and_not_with_the_next_one() {
    let (mut e, mut c) = (editor(), compiler());
    let layer = drawing(&mut e, &Id::root(), 0.25);
    let first = e.scene().placed_on(&layer)[0].clone();
    act(&mut e, |s| cmd::move_blocks(s, &[(s.layers[&layer].blocks[0].clone(), 10, layer.clone())]));
    act(&mut e, |s| cmd::resize_block(s, &s.layers[&layer].blocks[0], 10));
    run(&mut e, |s| cmd::add_drawing(s, &layer, 20));
    let cel = e.scene().cel_at(&layer, 20).unwrap().clone();
    act(&mut e, |s| cmd::draw(s, &cel, None, "", studio_model::Art { strokes: vec![stroke(0.5)], ..Default::default() }));
    let inner = run(&mut e, |s| cmd::add_drawing_layer(s, &first, "shoe", 13));
    let cel = e.scene().cel_at(&inner, 13).unwrap().clone();
    act(&mut e, |s| cmd::draw(s, &cel, None, "", studio_model::Art { strokes: vec![stroke(0.75)], ..Default::default() }));
    let shapes = |c: &mut Compiler, e: &Editor, frame| { let f = c.compile(e.scene(), &BTreeMap::new(), frame); assert!(f.problems.is_empty(), "{:?}", f.problems); f.shapes.len() };
    assert_eq!([9, 12, 13, 14, 20].map(|f| shapes(&mut c, &e, f)), [0, 1, 2, 1, 1]);
    // An effect on a layer there reaches the parts of the drawing, and only on its frames.
    let fx = run(&mut e, |s| cmd::add_layer(s, &first, "move"));
    run(&mut e, |s| cmd::add_node(s, &fx, Node { params: vec![("x".into(), studio_model::json::Value::float(5.0))], ..Node::new("core.transform") }, 15, 2));
    let brush = e.scene().main_node(&first).unwrap().clone();
    let node = e.scene().placed_on(&fx)[0].clone();
    act(&mut e, |s| cmd::apply(s, &node, &brush));
    assert_eq!([12, 13, 15, 20].map(|f| shapes(&mut c, &e, f)), [1, 2, 1, 1]);
    let moved = |c: &mut Compiler, frame| { let r = c.route_inside(e.scene(), &layer, &brush, frame).unwrap(); c.to_picture(&r, [0.0, 0.0]).unwrap()[0] };
    assert_eq!([12, 15, 16, 17].map(|f| moved(&mut c, f)), [0.0, 5.0, 5.0, 0.0]);
}
