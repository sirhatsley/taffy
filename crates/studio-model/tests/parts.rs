use studio_model::commands as cmd;
use studio_model::*;

fn run<T>(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<(Transaction, T), cmd::Refused>) -> T {
    let (t, value) = f(e.scene()).unwrap();
    e.apply(t).unwrap();
    value
}
fn act(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<Transaction, cmd::Refused>) {
    run(e, |s| Ok((f(s)?, ())));
}

#[test]
fn a_sketch_is_added_to_every_drawing_on_a_layer() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    run(&mut e, |s| cmd::add_drawing(s, &layer, 5));
    act(&mut e, |s| cmd::add_part_to_layer(s, &layer, &Node::new("core.boilLines"), true));
    // Drawings that come later get one too.
    run(&mut e, |s| cmd::cel_for_stroke(s, &layer, 9, true));
    let s = e.scene();
    assert_eq!(s.layers[&layer].blocks.len(), 3);
    for block in &s.layers[&layer].blocks {
        let group = &s.groups[&s.blocks[block].places];
        let kinds: Vec<_> = group.nodes.iter().map(|n| s.nodes[n].kind.as_str()).collect();
        assert_eq!(kinds, ["core.stroke", "core.boilLines", "core.sketch", "core.fill", "core.drawingPeg", "core.composite"]);
        let [stroke, sketch] = [0, 1].map(|i| &group.nodes[i]);
        assert_eq!(s.nodes[stroke].drawing, s.nodes[sketch].drawing);
        let from: Vec<_> = s.wires.values().filter(|w| w.to == *sketch).map(|w| (&w.from, &*w.output, &*w.socket)).collect();
        assert_eq!(from, [(stroke, "strokes", "strokes")]);
        assert!(s.wires.values().any(|w| w.from == *sketch && w.to == group.nodes[5] && w.is_image()));
    }
    assert!(e.problems().is_empty());
    // Doing it again changes nothing.
    let before = e.scene().nodes.len();
    act(&mut e, |s| cmd::add_part_to_layer(s, &layer, &Node::new("core.boilLines"), true));
    assert_eq!(e.scene().nodes.len(), before);
    act(&mut e, |s| cmd::remove_part_from_layer(s, &layer, "core.boilLines"));
    assert!(e.problems().is_empty() && e.scene().layers[&layer].parts.is_empty());
    assert!(e.scene().nodes.values().all(|n| n.kind != "core.boilLines"));
}

#[test]
fn rates_hold_pictures_from_where_they_start() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let shown = |e: &Editor, frames: std::ops::Range<i32>| frames.map(|f| e.scene().shown_frame(f)).collect::<Vec<_>>();
    assert_eq!(shown(&e, 0..5), [0, 1, 2, 3, 4]);
    act(&mut e, |s| cmd::set_rate(s, 3, 2));
    act(&mut e, |s| cmd::set_rate(s, 8, 3));
    assert_eq!(shown(&e, 0..15), [0, 1, 2, 3, 3, 5, 5, 7, 8, 8, 8, 11, 11, 11, 14]);
    assert_eq!((e.scene().rate_at(2), e.scene().rate_at(7)), ((0, 1), (3, 2)));
    // What shows is always shown as itself.
    assert!((0..48).all(|f| e.scene().shown_frame(e.scene().shown_frame(f)) == e.scene().shown_frame(f)));
    let pictures: Vec<i32> = (-3..=3).map(|by| e.scene().shown_after(6, by)).collect();
    assert_eq!(pictures, [1, 2, 3, 5, 7, 8, 11]);
    act(&mut e, |s| cmd::move_rate(s, 8, 1));
    assert_eq!(e.scene().info.rates, [(1, 3), (3, 2)]);
    act(&mut e, |s| cmd::remove_rate(s, 1));
    e.undo();
    assert!(cmd::set_rate(e.scene(), 5, 0).is_err() && cmd::move_rate(e.scene(), 40, 1).is_err());

    // Rates, the onion skin and sketches survive being saved.
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    act(&mut e, |s| cmd::set_onion_skin(s, &layer, false));
    act(&mut e, |s| cmd::add_part_to_layer(s, &layer, &Node::new("core.boilLines"), true));
    let cel = e.scene().cel_at(&layer, 0).unwrap().clone();
    let point = StrokePoint { path: PathPoint::default(), width: 0.5 };
    let color = Color::Fixed { space: "linear-srgb".into(), rgba: [0.0; 4] };
    let stroke = Stroke { id: Id::new("s"), color, points: vec![point], pencil: Some(4.0), brush: vec![], extra: vec![] };
    act(&mut e, |s| cmd::edit_art(s, &cel, "", |a| a.sketches.push(stroke)));
    let dir = std::env::temp_dir().join(format!("studio-parts-{}", Id::new("t")));
    store::save_scene(&dir, e.scene(), None).unwrap();
    let loaded = store::load_scene(&dir, &e.scene().info.id).unwrap();
    assert_eq!((&loaded.value, loaded.problems.len()), (e.scene(), 0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_group_is_put_into_the_onion_skin_as_a_whole() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let group = run(&mut e, |s| cmd::add_group(s, &Id::root(), "body"));
    let [a, b] = ["a", "b"].map(|n| run(&mut e, |s| cmd::add_drawing_layer(s, &group, n, 0)));
    act(&mut e, |s| cmd::set_onion_skin(s, &a, false));
    assert!(cmd::in_onion_skin(e.scene(), &group) && !cmd::in_onion_skin(e.scene(), &a));
    act(&mut e, |s| cmd::set_onion_skin(s, &group, false));
    assert!(!cmd::in_onion_skin(e.scene(), &b));
    e.undo();
    assert!(cmd::in_onion_skin(e.scene(), &b));
}

#[test]
fn a_part_of_the_preset_can_be_left_out_on_a_layer() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    let kinds = |s: &Scene| {
        let last = s.layers[&layer].blocks.last().unwrap();
        s.groups[&s.blocks[last].places].nodes.iter().map(|n| s.nodes[n].kind.trim_start_matches("core.").to_string()).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(kinds(e.scene()), "stroke sketch fill drawingPeg composite");
    act(&mut e, |s| cmd::remove_part_from_layer(s, &layer, "core.sketch"));
    run(&mut e, |s| cmd::add_drawing(s, &layer, 5));
    assert_eq!(kinds(e.scene()), "stroke fill drawingPeg composite");
    assert_eq!(cmd::new_parts(e.scene(), &layer), ["core.stroke", "core.fill", "core.drawingPeg"]);
    assert!(e.problems().is_empty());
    // Adding it again brings it back everywhere, and later drawings have one.
    act(&mut e, |s| cmd::add_part_to_layer(s, &layer, &Node::new("core.sketch"), true));
    run(&mut e, |s| cmd::add_drawing(s, &layer, 9));
    assert_eq!(e.scene().nodes.values().filter(|n| n.kind == "core.sketch").count(), 3);
    assert!(e.scene().layers[&layer].parts.is_empty() && e.scene().layers[&layer].without.is_empty());
    // One without a picture isn't connected to the composite.
    act(&mut e, |s| cmd::remove_part_from_layer(s, &layer, cmd::DRAWING_PEG));
    act(&mut e, |s| cmd::add_part_to_layer(s, &layer, &Node::new(cmd::DRAWING_PEG), false));
    let s = e.scene();
    let pegs: Vec<&Id> = s.nodes.iter().filter(|(_, n)| n.kind == cmd::DRAWING_PEG).map(|n| n.0).collect();
    assert!(pegs.len() == 3 && pegs.iter().all(|p| s.wires.values().all(|w| w.from != **p) && s.wires.values().any(|w| w.to == **p && w.socket == cmd::STROKES)));
    // Every part gets the strokes, which is where the timing is from.
    let parts = s.nodes.iter().filter(|(_, n)| n.drawing.is_some() && n.kind != cmd::STROKE);
    assert!(parts.into_iter().all(|(id, _)| s.wires.values().any(|w| w.to == *id && w.socket == cmd::STROKES && s.nodes[&w.from].kind == cmd::STROKE)));
}

#[test]
fn pictures_go_on_frames_like_strokes_do() {
    let mut e = Editor::new(Scene::new("Shot", 24));
    let (t, layer) = cmd::add_preset(e.scene(), &Id::root(), &Preset::bitmap_id(), "tree", 0).unwrap();
    e.apply(t).unwrap();
    let files = |names: &[&str]| names.iter().map(|n| format!("media/{n}.png")).collect::<Vec<_>>();
    let shown = |e: &Editor| -> String {
        let one = |f| e.scene().cel_at(&layer, f).and_then(|c| e.scene().cels[c].art.as_ref()?.picture.clone());
        (0..6).map(|f| one(f).map_or('.', |p| p.chars().nth(6).unwrap())).collect()
    };
    e.apply(cmd::place_pictures(e.scene(), &layer, 0, &files(&["a"])).unwrap()).unwrap();
    assert_eq!(shown(&e), "a.....");
    // The block of the first picture gets longer.
    e.apply(cmd::place_pictures(e.scene(), &layer, 0, &files(&["a", "b", "c"])).unwrap()).unwrap();
    assert_eq!((shown(&e), e.scene().layers[&layer].blocks.len()), ("abc...".into(), 1));
    let block = e.scene().layers[&layer].blocks[0].clone();
    e.apply(cmd::resize_block(e.scene(), &block, 6).unwrap()).unwrap();
    // A held frame gets a picture of its own, and the others stay.
    e.apply(cmd::place_pictures(e.scene(), &layer, 4, &files(&["d"])).unwrap()).unwrap();
    assert_eq!(shown(&e), "abccdd");
    // Strokes can be added in front, and go on the same drawings.
    let t = cmd::add_part_to_layer(e.scene(), &layer, &Node::new(cmd::FILL), true).unwrap();
    e.apply(t).unwrap();
    let t = cmd::add_part_to_layer(e.scene(), &layer, &Node::new(cmd::STROKE), true).unwrap();
    e.apply(t).unwrap();
    let group = &e.scene().groups[&e.scene().blocks[&block].places];
    let kinds: Vec<&str> = group.nodes.iter().map(|n| &*e.scene().nodes[n].kind).collect();
    assert_eq!(kinds, [cmd::STROKE, cmd::FILL, cmd::BITMAP, cmd::COMPOSITE]);
    e.undo();
    e.undo();
    e.undo();
    assert_eq!(shown(&e), "abcccc");
}

#[test]
fn trimming_leaves_a_video_where_it_is() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let (t, layer) = cmd::add_layer(e.scene(), &Id::root(), "clip").unwrap();
    e.apply(t).unwrap();
    let mut node = Node::new("core.video");
    node.params.push((cmd::FILES.into(), studio_model::json::Value::Object(vec![])));
    let (t, block) = cmd::add_node(e.scene(), &layer, node, 10, 20).unwrap();
    e.apply(t).unwrap();
    let place = |e: &Editor| (e.scene().blocks[&block].start, e.scene().blocks[&block].from);
    e.apply(cmd::trim_start(e.scene(), &block, 14).unwrap()).unwrap();
    assert_eq!(place(&e), (14, 4));
    e.apply(cmd::trim_start(e.scene(), &block, 8).unwrap()).unwrap();
    assert_eq!(place(&e), (8, -2));
    e.apply(cmd::set_from(e.scene(), &block, 5).unwrap()).unwrap();
    let (t, copy) = cmd::copy_block(e.scene(), &block, &layer, 35).unwrap();
    e.apply(t).unwrap();
    assert_eq!(e.scene().blocks[&copy].from, 5);
    // It only gets as long as there is room for.
    e.apply(cmd::fit_block(e.scene(), &block, 100).unwrap()).unwrap();
    assert_eq!(e.scene().blocks[&block].end(), 35);
}
