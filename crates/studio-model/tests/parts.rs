use studio_model::commands as cmd;
use std::sync::Arc;
use studio_model::*;

fn run<T>(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<(Transaction, T), cmd::Refused>) -> T {
    let (t, value) = f(e.scene()).unwrap();
    e.apply(t).unwrap();
    value
}
fn act(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<Transaction, cmd::Refused>) {
    run(e, |s| Ok((f(s)?, ())));
}

/// Adds a node to every drawing on a layer.
fn to_all(e: &mut Editor, layer: &Id, node: Node) {
    let groups: Vec<Id> = e.scene().placed_on(layer).into_iter().cloned().collect();
    groups.iter().for_each(|g| drop(run(e, |s| cmd::add_part(s, g, node.clone()))));
}

/// A scene of a project where every new drawing has Drawing Pegs as well.
fn with_pegs() -> Scene {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    to_all(&mut e, &layer, Node::new(cmd::DRAWING_PEG));
    let preset = Preset::of(e.scene(), &layer, 0, "Drawing").unwrap();
    Scene { presets: Arc::new([(Preset::drawing_id(), Arc::new(preset))].into()), ..Scene::new("Shot", 48) }
}

#[test]
fn a_node_goes_into_one_drawing_and_not_the_others_on_its_layer() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    run(&mut e, |s| cmd::add_drawing(s, &layer, 5));
    let [first, second]: [Id; 2] = e.scene().placed_on(&layer).into_iter().cloned().collect::<Vec<_>>().try_into().unwrap();
    let new = run(&mut e, |s| cmd::add_part(s, &first, Node::new("core.boilLines")));
    // Neither do the ones that come later.
    run(&mut e, |s| cmd::cel_for_stroke(s, &layer, 9, true));
    let third = e.scene().placed_on(&layer)[2].clone();
    let kinds = |e: &Editor, group: &Id| e.scene().groups[group].nodes.iter().map(|n| e.scene().nodes[n].kind.trim_start_matches("core.").to_string()).collect::<Vec<_>>().join(" ");
    let usual = "stroke fill composite";
    assert_eq!([&first, &second, &third].map(|g| kinds(&e, g)), ["stroke boilLines fill composite", usual, usual]);
    let s = e.scene();
    let [stroke, boil, fill] = [0, 1, 2].map(|i| &s.groups[&first].nodes[i]);
    assert_eq!((boil, &s.nodes[stroke].drawing), (&new, &s.nodes[fill].drawing));
    // One that isn't known works with the strokes. The others only need the timing.
    for (node, what) in [(boil, "strokes"), (fill, "timing")] {
        let from: Vec<_> = s.wires.values().filter(|w| w.to == *node).map(|w| (&w.from, &*w.output, &*w.socket)).collect();
        assert_eq!(from, [(stroke, what, what)]);
    }
    assert!(s.wires.values().any(|w| w.from == *fill && w.to == s.groups[&first].nodes[3] && w.is_image()));
    // The same goes for taking one out, and for tags.
    let fill = fill.clone();
    act(&mut e, |s| cmd::remove_items(s, std::slice::from_ref(&fill), false));
    assert_eq!([&first, &second].map(|g| kinds(&e, g)), ["stroke boilLines composite", usual]);
    act(&mut e, |s| cmd::set_tagged(s, std::slice::from_ref(&new), Some(Tag::Lime)));
    assert_eq!(e.scene().nodes.values().filter(|n| n.tag == Some(Tag::Lime)).count(), 1);
    assert!(e.problems().is_empty());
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

    // Rates, the onion skin and pencil strokes survive being saved.
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    act(&mut e, |s| cmd::set_onion_skin(s, &layer, false));
    to_all(&mut e, &layer, Node::new("core.boilLines"));
    let cel = e.scene().cel_at(&layer, 0).unwrap().clone();
    let point = StrokePoint { path: PathPoint::default(), width: 0.5 };
    let color = Color::Fixed { space: "linear-srgb".into(), rgba: [0.0; 4] };
    let stroke = Stroke { id: Id::new("s"), color, points: vec![point], pencil: Some(4.0), brush: vec![], extra: vec![] };
    act(&mut e, |s| cmd::edit_art(s, &cel, "", |a| a.strokes.push(stroke)));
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
fn the_onion_skin_can_always_show_a_picture() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let frames = |e: &Editor| e.scene().info.onion_markers().iter().map(|m| m.at).collect::<Vec<_>>();
    for frame in [9, 4, 5] {
        act(&mut e, |s| Ok(cmd::toggle_onion_marker(s, frame)));
    }
    assert_eq!(frames(&e), [4, 5, 9]);
    // On twos, frames 4 and 5 are one picture, and so are 8 and 9.
    act(&mut e, |s| cmd::set_rate(s, 0, 2));
    act(&mut e, |s| Ok(cmd::toggle_onion_marker(s, 8)));
    act(&mut e, |s| Ok(cmd::toggle_onion_marker(s, 5)));
    assert_eq!(frames(&e), [0; 0]);
    act(&mut e, |s| Ok(cmd::toggle_onion_marker(s, 21)));
    assert_eq!(frames(&e), [20]);
    e.undo();
    assert_eq!(frames(&e), [0; 0]);

    let markers = vec![Marker { at: 12, opacity: Some(0.25) }, Marker::new(-1), Marker::new(3)];
    act(&mut e, |s| Ok(cmd::set_onion_markers(s, markers.clone())));
    assert_eq!(e.scene().info.onion_markers(), [markers[2], markers[0]]);
    let dir = std::env::temp_dir().join(format!("studio-markers-{}", Id::new("t")));
    store::save_scene(&dir, e.scene(), None).unwrap();
    let loaded = store::load_scene(&dir, &e.scene().info.id).unwrap();
    assert_eq!((&loaded.value, loaded.problems.len()), (e.scene(), 0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_drawing_gets_its_parts_from_the_preset_and_can_lose_and_get_them() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    assert_eq!(cmd::new_parts(e.scene(), &layer), ["core.stroke", "core.fill"]);
    let old = e.scene().nodes.iter().find(|(_, n)| n.kind == cmd::FILL).unwrap().0.clone();
    act(&mut e, |s| cmd::remove_items(s, std::slice::from_ref(&old), false));
    to_all(&mut e, &layer, Node::new(cmd::DRAWING_PEG));
    to_all(&mut e, &layer, Node::new(cmd::FILL));
    // Its pegs go to the composite, but no picture does.
    let s = e.scene();
    let pegs: Vec<&Id> = s.nodes.iter().filter(|(_, n)| n.kind == cmd::DRAWING_PEG).map(|n| n.0).collect();
    assert!(pegs.len() == 1 && pegs.iter().all(|p| s.wires.values().filter(|w| w.from == **p).map(|w| (&*w.output, &*s.nodes[&w.to].kind)).eq([(cmd::PEGS, cmd::COMPOSITE)]) && s.wires.values().any(|w| w.to == **p && w.socket == TIMING)));
    // Every part gets its timing from the Brush node.
    let parts = s.nodes.iter().filter(|(_, n)| n.drawing.is_some() && n.kind != cmd::STROKE);
    assert!(parts.into_iter().all(|(id, _)| s.wires.values().any(|w| w.to == *id && w.socket == TIMING && s.nodes[&w.from].kind == cmd::STROKE)));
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
    to_all(&mut e, &layer, Node::new(cmd::FILL));
    to_all(&mut e, &layer, Node::new(cmd::STROKE));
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

#[test]
fn pegs_are_wired_to_what_uses_them() {
    let mut e = Editor::new(with_pegs());
    let root = Id::root();
    let [arm, leg] = ["arm", "leg"].map(|n| run(&mut e, |s| cmd::add_drawing_layer(s, &root, n, 0)));
    for (layer, names) in [(&arm, &["elbow", "hand"][..]), (&leg, &["foot"])] {
        let cel = e.scene().cel_at(layer, 0).unwrap().clone();
        let peg = |n: &&str| Peg { name: n.to_string(), at: [0.0; 2], extra: vec![] };
        act(&mut e, |s| cmd::edit_art(s, &cel, "", |a| a.pegs = names.iter().map(peg).collect()));
    }
    let get = run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new("core.getPeg"), None));
    let sources = |s: &Scene| {
        let layer = |w: &Wire| s.layers[s.layer_of(&cmd::parent(s, &w.from).unwrap()).unwrap()].name.clone();
        let mut all: Vec<_> = s.wires.values().filter(|w| w.output == cmd::PEGS && w.to == get && w.socket == "peg").map(|w| layer(w)).collect();
        all.sort();
        all.join(" ")
    };
    let used = |s: &Scene| s.nodes[&get].params.iter().find_map(|(_, v)| cmd::read_peg_reference(v)).map(|r| r.1);
    assert_eq!(sources(e.scene()), "");
    // Choosing a peg connects it, also on drawings that are made later.
    act(&mut e, |s| cmd::set_param(s, &get, "peg", cmd::peg_reference(&arm, "hand")));
    assert_eq!(sources(e.scene()), "arm");
    run(&mut e, |s| cmd::add_drawing(s, &arm, 5));
    assert_eq!(sources(e.scene()), "arm arm");
    act(&mut e, |s| cmd::set_param(s, &get, "peg", cmd::peg_reference(&leg, "foot")));
    assert_eq!(sources(e.scene()), "leg");
    // Connecting chooses one. A drawing stands for its pegs.
    let drawing = e.scene().placed_on(&arm)[0].clone();
    act(&mut e, |s| cmd::connect_value(s, &drawing, cmd::PEGS, &get, "peg"));
    assert_eq!((sources(e.scene()), used(e.scene()).as_deref()), ("arm arm".into(), Some("elbow")));
    // A copy is connected as well, and deleting the drawings ends that.
    let copy = run(&mut e, |s| cmd::duplicate(s, std::slice::from_ref(&get))).remove(0);
    assert_eq!(e.scene().wires.values().filter(|w| w.to == copy).count(), 2);
    let blocks = e.scene().layers[&arm].blocks.clone();
    act(&mut e, |s| cmd::remove_blocks(s, &blocks[..1]));
    assert_eq!(sources(e.scene()), "arm");
    e.undo();
    // They come from the composite. If a drawing's pegs don't go there, nothing
    // outside of it gets them, until they do again.
    let peg = e.scene().nodes.iter().find(|(id, n)| n.kind == cmd::DRAWING_PEG && cmd::parent(e.scene(), id).as_ref() == Some(&drawing)).unwrap().0.clone();
    let (wire, to) = e.scene().wires.iter().find(|(_, w)| w.from == peg).map(|(id, w)| (id.clone(), w.to.clone())).unwrap();
    assert!(e.scene().wires.values().any(|w| w.from == to && w.to == get));
    act(&mut e, |s| cmd::disconnect(s, &wire));
    assert_eq!((sources(e.scene()), used(e.scene()).as_deref()), ("arm".into(), Some("elbow")));
    act(&mut e, |s| cmd::connect_value(s, &peg, cmd::PEGS, &to, cmd::PEGS));
    assert_eq!(sources(e.scene()), "arm arm");
    // Only that of the drawing itself takes them.
    let main = cmd::composite(e.scene(), &root).unwrap();
    assert_eq!(cmd::connect_value(e.scene(), &peg, cmd::PEGS, &main, cmd::PEGS).unwrap_err(), cmd::Refused::NotHere);
    // Without one of the wires, it uses none of them.
    let wire = e.scene().wires.iter().find(|(_, w)| w.to == get).unwrap().0.clone();
    act(&mut e, |s| cmd::disconnect(s, &wire));
    assert_eq!((sources(e.scene()), used(e.scene())), (String::new(), None));
    assert!(e.problems().is_empty());
}

#[test]
fn drawings_from_before_the_brush_had_a_timing_are_changed_when_they_are_opened() {
    let mut e = Editor::new(with_pegs());
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    to_all(&mut e, &layer, Node::new("core.drawOn"));
    let get = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new("core.getPeg"), [0.0; 2]));
    act(&mut e, |s| cmd::set_param(s, &get, "peg", cmd::peg_reference(&layer, "hand")));
    let mut old = e.scene().clone();
    let wires = Arc::make_mut(&mut old.wires);
    // The composite only got pictures, and what used a peg had no wire.
    wires.retain(|_, w| w.output != cmd::PEGS);
    for wire in wires.values_mut().map(Arc::make_mut).filter(|w| w.output == TIMING) {
        (wire.output, wire.socket) = (cmd::STROKES.into(), cmd::STROKES.into());
    }
    let dir = std::env::temp_dir().join(format!("studio-timing-{}", Id::new("t")));
    store::save_scene(&dir, &old, None).unwrap();
    let path = dir.join("scenes").join(old.info.id.to_string()).join("scene.json");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replacen(r#""version": 10"#, r#""version": 7"#, 1)).unwrap();
    let new = store::load_scene(&dir, &old.info.id).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(new.problems.is_empty(), "{:?}", new.problems);
    let list = |s: &Scene| {
        let mut all: Vec<_> = s.wires.values().map(|w| (w.from.clone(), w.output.clone(), w.to.clone(), w.socket.clone())).collect();
        all.sort();
        all
    };
    assert_eq!(list(&new.value), list(e.scene()));
    assert_eq!(new.value.wires.values().filter(|w| w.output == cmd::STROKES).count(), 1, "Draw On still gets them");

    let usual = Preset::clone(&with_pegs().presets[&Preset::drawing_id()]);
    let mut preset = usual.clone();
    let pegs = preset.wires.iter().find(|(_, w)| w.output == cmd::PEGS).unwrap().0.clone();
    preset.wires.remove(&pegs);
    preset.wires.values_mut().filter(|w| w.output == TIMING).for_each(|w| (w.output, w.socket) = (cmd::STROKES.into(), cmd::STROKES.into()));
    let ends = |p: &Preset| p.wires.values().map(|w| (w.from.clone(), w.output.clone(), w.to.clone(), w.socket.clone())).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(ends(&Preset::read(preset.write()).unwrap()), ends(&usual));
}

#[test]
fn a_brush_only_passes_the_timing_on() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let mouths = Node { params: vec![(TIMING.into(), json::parse(r#"[[0,"A"],[3,"B"]]"#).unwrap())], ..Node::new("core.lipSync") };
    let (layer, node) = run(&mut e, |s| cmd::add_drawing_with(s, &Id::root(), "mouth", 0, mouths).map(|(t, [layer, node])| (t, (layer, node))));
    let group = e.scene().placed_on(&layer)[0].clone();
    assert_eq!(e.scene().timed_by(&group).map(|t| t.0), Some(&node));
    let (layer, fill) = run(&mut e, |s| cmd::add_drawing_with(s, &Id::root(), "b", 0, Node::new(cmd::FILL)).map(|(t, [layer, node])| (t, (layer, node))));
    assert_eq!((e.scene().nodes[&fill].kind.as_str(), e.scene().timed_by(e.scene().placed_on(&layer)[0])), (cmd::FILL, None));
}

#[test]
fn a_drawing_can_have_several_nodes_of_a_type_with_art_of_their_own() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    let group = e.scene().placed_on(&layer)[0].clone();
    let cel = e.scene().cel_at(&layer, 0).unwrap().clone();
    let art = |s: &Scene, id: &Id| s.cels[&cel].art.as_ref().unwrap().own(s.nodes[id].own.as_deref()).clone();
    let [one, two] = [Art { picture: Some("1".into()), ..Art::default() }, Art { picture: Some("2".into()), ..Art::default() }];
    let brush = run(&mut e, |s| cmd::add_part(s, &group, Node::new(cmd::STROKE)));
    let first = e.scene().nodes_in(&group).into_iter().find(|n| e.scene().nodes[*n].part() == cmd::STROKE).unwrap().clone();
    assert_eq!((e.scene().nodes[&brush].part(), e.scene().nodes[&brush].drawing == e.scene().nodes[&first].drawing), ("core.stroke#stroke2".into(), true));
    for (id, new) in [(&first, &one), (&brush, &two)] {
        act(&mut e, |s| cmd::draw(s, &cel, s.nodes[id].own.as_deref(), "Draw", new.clone()));
    }
    assert!(art(e.scene(), &first).picture == one.picture && art(e.scene(), &brush) == two);
    let written = e.scene().cels[&cel].art.as_ref().unwrap().write();
    assert_eq!(Art::read(written).unwrap(), *e.scene().cels[&cel].art.as_ref().unwrap());

    // A copy starts out the same, and is then on its own.
    let copy = run(&mut e, |s| cmd::duplicate(s, std::slice::from_ref(&brush))).remove(0);
    assert!(art(e.scene(), &copy) == two && e.scene().nodes[&copy].own != e.scene().nodes[&brush].own);
    // What was drawn with one that is gone doesn't show up in another.
    act(&mut e, |s| cmd::remove_items(s, std::slice::from_ref(&brush), false));
    let next = run(&mut e, |s| cmd::add_part(s, &group, Node::new(cmd::STROKE)));
    assert_eq!(art(e.scene(), &next), Art::default());

    assert!(e.problems().is_empty());
}

#[test]
fn a_drawing_can_hold_groups_and_presets_or_nothing() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    let group = e.scene().placed_on(&layer)[0].clone();
    let front = |s: &Scene| {
        let mix = cmd::composite(s, &group).unwrap();
        let name = |id: &Id| s.nodes.get(id).map_or_else(|| s.groups[id].name.clone(), |n| n.kind.clone());
        studio_model::order::inputs(s).remove(&mix).unwrap().into_iter().map(name).collect::<Vec<_>>()
    };
    assert_eq!(front(e.scene()), ["core.stroke", "core.fill"]);
    let nodes = e.scene().groups[&group].nodes[1..2].to_vec();
    let inner = run(&mut e, |s| cmd::group_items(s, &nodes, "rough"));
    // It takes their place, and is still part of the drawing.
    assert_eq!(front(e.scene()), ["core.stroke", "rough"]);
    assert!(!cmd::holds_rows(e.scene(), &inner) && e.scene().holds(&group, &nodes[0]));
    assert!(e.scene().effect_inside(&layer, &nodes[0], 0).unwrap().cel.is_some());
    let brush = run(&mut e, |s| cmd::add_part(s, &inner, Node::new(cmd::STROKE)));
    assert_eq!(cmd::parent(e.scene(), &brush), Some(inner.clone()));

    // A drawing in a drawing is a group with art of its own.
    let more = run(&mut e, |s| cmd::add_preset(s, &group, &Preset::drawing_id(), "more", 0));
    let s = e.scene();
    assert_eq!((s.drawings.len(), s.nodes_in(&more).len(), cmd::parent(s, &more)), (1, 3, Some(group.clone())));
    let parts: Vec<String> = s.nodes_in(&group).into_iter().map(|n| s.nodes[n].part()).filter(|p| p != cmd::COMPOSITE).collect();
    assert_eq!(parts.iter().collect::<std::collections::BTreeSet<_>>().len(), parts.len());

    // One without anything to draw with is only a group, until it gets something.
    let all: Vec<Id> = cmd::members(e.scene(), &group).into_iter().cloned().collect();
    act(&mut e, |s| cmd::remove_items(s, &all, false));
    assert!(e.problems().is_empty() && e.scene().cel_at(&layer, 0).is_none());
    run(&mut e, |s| cmd::add_part(s, &group, Node::new(cmd::STROKE)));
    assert!(e.problems().is_empty() && e.scene().cel_at(&layer, 0).is_some());
}

#[test]
fn a_fill_beside_a_brush_follows_its_timing() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let (layer, brush) = run(&mut e, |s| cmd::add_drawn_node(s, &Id::root(), "ink", 2, Node::new(cmd::STROKE)).map(|(t, [l, n])| (t, (l, n))));
    let own = |own: &str, kind: &str| Node { own: Some(own.into()), ..Node::new(kind) };
    let fill = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), own("f", cmd::FILL), None));
    let cel = |s: &Scene, frame| s.effect_at(&fill, frame).and_then(|e| e.cel.cloned());
    assert_eq!(cel(e.scene(), 2), None);
    act(&mut e, |s| cmd::connect_value(s, &brush, TIMING, &fill, TIMING));
    assert_eq!((cel(e.scene(), 2), cel(e.scene(), 3)), (e.scene().cel_at(&layer, 2).cloned(), None));
    assert!(cel(e.scene(), 2).is_some() && e.scene().effect_at(&fill, 2).unwrap().layer == Some(&layer));
    // A drawing that comes later on the layer is another node, which it follows as well.
    run(&mut e, |s| cmd::add_drawing(s, &layer, 6));
    assert_eq!(e.scene().placed_on(&layer).len(), 2);
    assert!(cel(e.scene(), 6).is_some() && cel(e.scene(), 6) == e.scene().cel_at(&layer, 6).cloned());
    // So do pegs.
    let peg = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), own("p", cmd::DRAWING_PEG), None));
    act(&mut e, |s| cmd::connect_value(s, &brush, TIMING, &peg, TIMING));
    let at = cel(e.scene(), 2).unwrap();
    let hand = Art { pegs: vec![Peg { name: "hand".into(), at: [1.0; 2], extra: vec![] }], ..Art::default() };
    act(&mut e, |s| cmd::draw(s, &at, Some("p"), "Peg", hand));
    let get = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new("core.getPeg"), None));
    act(&mut e, |s| cmd::connect_value(s, &peg, cmd::PEGS, &get, "peg"));
    assert_eq!(e.scene().nodes[&get].params.iter().find_map(|(_, v)| cmd::read_peg_reference(v)), Some((layer, "hand".into())));
    assert!(e.scene().wires.values().any(|w| w.from == peg && w.to == get) && e.problems().is_empty());
}

#[test]
fn an_empty_fill_can_give_up_its_own_drawings() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let one = |s: &Scene, name: &str, kind: &str| cmd::add_drawn_node(s, &Id::root(), name, 2, Node::new(kind)).map(|(t, [l, n])| (t, (l, n)));
    let (ink, brush) = run(&mut e, |s| one(s, "ink", cmd::STROKE));
    let (colors, fill) = run(&mut e, |s| one(s, "colors", cmd::FILL));
    let before = e.scene().clone();
    act(&mut e, |s| cmd::connect_value(s, &brush, TIMING, &fill, TIMING));
    let s = e.scene();
    assert_eq!((s.layers.contains_key(&colors), s.follows(&fill, 2).map(|f| f.0), s.blocks.len()), (false, Some(&ink), 1));
    assert_eq!(s.effect_at(&fill, 2).unwrap().cel, s.cel_at(&ink, 2));
    assert!(s.wires.values().any(|w| w.is_image() && w.from == fill) && e.problems().is_empty());
    e.undo();
    assert_eq!(*e.scene(), before);
    // In a drawing they share the cels already, so nothing changes.
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    let group = e.scene().placed_on(&layer)[0].clone();
    let find = |kind: &str| e.scene().nodes_in(&group).into_iter().find(|n| e.scene().nodes[*n].kind == kind).unwrap().clone();
    let (brush, fill) = (find(cmd::STROKE), find(cmd::FILL));
    act(&mut e, |s| cmd::connect_value(s, &brush, TIMING, &fill, TIMING));
    assert!(e.scene().nodes[&fill].drawing.is_some());
}

#[test]
fn a_tag_decides_which_node_stands_for_a_drawing() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    run(&mut e, |s| cmd::add_drawing(s, &layer, 5));
    let mains = |e: &Editor| -> Vec<String> { e.scene().placed_on(&layer).into_iter().map(|p| e.scene().nodes[e.scene().main_node(p).unwrap()].kind.clone()).collect() };
    assert_eq!(mains(&e), [cmd::STROKE; 2]);
    let find = |e: &Editor, kind: &str| e.scene().nodes.iter().find(|(_, n)| n.kind == kind).unwrap().0.clone();
    let [brush, fill] = [cmd::STROKE, cmd::FILL].map(|k| find(&e, k));
    // It only goes for that drawing.
    let first = e.scene().placed_on(&layer).iter().position(|p| e.scene().holds(p, &brush)).unwrap();
    let fill = if e.scene().holds(e.scene().placed_on(&layer)[first], &fill) { fill } else { e.scene().nodes_in(e.scene().placed_on(&layer)[first]).into_iter().find(|n| e.scene().nodes[*n].kind == cmd::FILL).unwrap().clone() };
    act(&mut e, |s| cmd::set_tagged(s, std::slice::from_ref(&fill), Some(Tag::Lime)));
    assert_eq!(mains(&e), [cmd::STROKE; 2], "the first one counts");
    act(&mut e, |s| cmd::set_tagged(s, std::slice::from_ref(&brush), None));
    assert_eq!((mains(&e)[first].as_str(), mains(&e)[1 - first].as_str()), (cmd::FILL, cmd::STROKE));
    act(&mut e, |s| cmd::set_tagged(s, std::slice::from_ref(&fill), None));
    assert_eq!(mains(&e), [cmd::STROKE; 2], "without any tag");
    // Another Brush doesn't take over from the first one, though it is in front.
    act(&mut e, |s| cmd::set_tagged(s, std::slice::from_ref(&brush), Some(Tag::Lime)));
    let group = e.scene().placed_on(&layer)[first].clone();
    let second = run(&mut e, |s| cmd::add_part(s, &group, Node::new(cmd::STROKE)));
    act(&mut e, |s| cmd::set_tagged(s, std::slice::from_ref(&second), Some(Tag::Lime)));
    assert!(e.scene().nodes[e.scene().main_node(&group).unwrap()].own.is_none());
    // The layer itself has one of its own.
    assert!(!e.scene().is_tagged(&layer));
    act(&mut e, |s| cmd::set_tagged(s, std::slice::from_ref(&layer), Some(Tag::Lime)));
    assert!(e.scene().placed_on(&layer).iter().all(|p| e.scene().tag(p) == Some(Tag::Lime)));
    assert!(e.problems().is_empty());
}

#[test]
fn a_new_scene_has_an_output_and_a_composite() {
    let scene = Scene::new("Shot", 48);
    let kinds: Vec<_> = scene.nodes.values().map(|n| n.kind.as_str()).collect();
    assert_eq!((kinds, scene.layers.len(), scene.blocks.len(), scene.drawings.len()), (vec![cmd::COMPOSITE], 0, 0, 0));
    assert_eq!(scene.wires.values().filter(|w| w.to == Id::root()).count(), 1);
}

#[test]
fn a_sketch_from_before_format_10_becomes_a_brush_that_is_marked_as_one() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    to_all(&mut e, &layer, Node::new(cmd::STROKE));
    let cel = e.scene().cel_at(&layer, 0).unwrap().clone();
    let color = Color::Fixed { space: "linear-srgb".into(), rgba: [0.0; 4] };
    let line = |id: &str| Stroke { id: Id::parse(id).unwrap(), color: color.clone(), points: vec![StrokePoint::default()], pencil: Some(4.0), brush: vec![], extra: vec![] };
    act(&mut e, |s| cmd::edit_art(s, &cel, "", |a| {
        a.strokes.push(line("s-ink"));
        a.more.insert("stroke2".into(), Art { strokes: vec![line("s-second")], ..Art::default() });
    }));
    // As it was saved then: one with the drawing's own list, and one more in the graph.
    let dir = std::env::temp_dir().join(format!("studio-sketch-{}", Id::new("t")));
    store::save_scene(&dir, e.scene(), None).unwrap();
    let folder = dir.join("scenes").join(e.scene().info.id.to_string());
    let change = |path: std::path::PathBuf, from: &str, to: &str| {
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{from} is not in {text}");
        std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
    };
    let file = folder.join("scene.json");
    let second = e.scene().nodes.iter().find(|(_, n)| n.own.is_some()).unwrap().0.clone();
    let mut fields = json::Fields::new(json::parse(&std::fs::read_to_string(&file).unwrap()).unwrap()).unwrap().rest();
    let nodes = &mut fields.iter_mut().find(|(k, _)| k == "nodes").unwrap().1;
    let json::Value::Object(all) = nodes else { panic!() };
    let json::Value::Object(node) = &mut all.iter_mut().find(|(id, _)| *id == second.to_string()).unwrap().1 else { panic!() };
    node.retain(|(k, _)| k != "own");
    node.iter_mut().find(|(k, _)| k == "type").unwrap().1 = json::Value::text("core.sketch");
    std::fs::write(&file, json::write(&json::Value::Object(fields)).replacen(r#""version": 10"#, r#""version": 9"#, 1)).unwrap();
    let art = json::write(&line("s-rough").write());
    change(folder.join("cels").join(format!("{cel}.json")), r#""fills""#, &format!(r#""sketches": [{art}], "fills""#));

    let loaded = store::load_scene(&dir, &e.scene().info.id).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    let s = loaded.value;
    let node = &s.nodes[&second];
    let has = |name: &str| node.params.iter().any(|(k, _)| k == name);
    assert!(node.kind == cmd::STROKE && has(cmd::SKETCH) && has("color") && has("brush"));
    let art = s.cels[&cel].art.as_ref().unwrap();
    let ids = |own: Option<&str>| art.own(own).strokes.iter().map(|s| s.id.to_string()).collect::<Vec<_>>();
    assert_eq!((ids(None), ids(node.own.as_deref()), ids(Some("stroke2"))), (vec!["s-ink".to_string()], vec!["s-rough".to_string()], vec!["s-second".to_string()]));
    // Reading it again changes nothing more.
    assert_eq!(Node::read(node.write()).unwrap(), **node);
}
