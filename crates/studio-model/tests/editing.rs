use studio_model::commands::{self as cmd, Refused};
use studio_model::*;

fn stroke(x: f32) -> Stroke {
    let point = |x| StrokePoint { path: PathPoint { position: [x, 0.1], ..Default::default() }, width: 2.5 };
    Stroke {
        id: Id::new("s"),
        color: Color::Fixed { space: "linear-srgb".into(), rgba: [4.0, 0.0, 0.0, 1.0] },
        points: vec![point(x), point(x + 1.0)],
        pencil: None, brush: vec![], extra: vec![],
    }
}

fn fill() -> Fill {
    let color = Color::Named { model: Id::new("cm"), color: Id::new("k") };
    Fill { id: Id::new("f"), color, contours: vec![vec![PathPoint::default(); 3]], extra: vec![] }
}

/// Applies a command that also returns a new ID.
fn run(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<(Transaction, Id), Refused>) -> Id {
    let (t, id) = f(e.scene()).unwrap();
    e.apply(t).unwrap();
    id
}
fn act(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<Transaction, Refused>) {
    let t = f(e.scene()).unwrap();
    e.apply(t).unwrap();
}

/// A legs layer with one 8-frame block.
fn legs() -> (Editor, Id, Id) {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let group = run(&mut e, |s| cmd::add_group(s, &Id::root(), "character"));
    let layer = run(&mut e, |s| cmd::add_layer(s, &group, "legs"));
    let block = run(&mut e, |s| cmd::add_drawing(s, &layer, 0));
    act(&mut e, |s| cmd::resize_block(s, &block, 8));
    (e, layer, block)
}

fn art<'a>(e: &'a Editor, layer: &Id, frame: i32) -> &'a Art {
    let cel = e.scene().cel_at(layer, frame).unwrap();
    e.scene().cels[cel].art.as_ref().unwrap()
}

#[test]
fn add_drawing_makes_a_stroke_and_fill_that_share_cels() {
    let (e, _, block) = legs();
    let s = e.scene();
    let group = &s.groups[&s.blocks[&block].places];
    assert_eq!(group.name, "legs-1");
    let nodes: Vec<_> = group.nodes.iter().map(|n| &s.nodes[n]).collect();
    assert_eq!((nodes[0].kind.as_str(), nodes[2].kind.as_str()), ("core.stroke", "core.fill"));
    assert_eq!(nodes[0].drawing, nodes[2].drawing);
    // They meet in a composite that makes them one layer.
    assert_eq!((nodes[4].kind.as_str(), &nodes[4].params), (cmd::COMPOSITE, &vec![("flatten".to_string(), json::Value::Bool(true))]));
    assert_eq!(cmd::composite(s, &s.blocks[&block].places).as_ref(), Some(&group.nodes[4]));
}

#[test]
fn drawing_on_a_held_frame_edits_the_held_cel() {
    let (mut e, layer, block) = legs();
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 5, stroke(0.0), false));
    assert_eq!(e.scene().blocks[&block].cels.len(), 1);
    assert_eq!(art(&e, &layer, 0).strokes.len(), 1);
}

#[test]
fn auto_create_starts_a_cel_only_on_held_frames() {
    let (mut e, layer, block) = legs();
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 0, stroke(0.0), true));
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 4, stroke(1.0), true));
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 4, stroke(2.0), true));
    // A cel inserted before an existing one holds only until that one.
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 2, stroke(3.0), true));
    let starts: Vec<i32> = e.scene().blocks[&block].cels.iter().map(|c| c.0).collect();
    assert_eq!(starts, [0, 2, 4]);
    let counts: Vec<usize> = (0..8).map(|f| art(&e, &layer, f).strokes.len()).collect();
    assert_eq!(counts, [1, 1, 1, 1, 2, 2, 2, 2]);
}

#[test]
fn empty_layer_needs_auto_create() {
    let (mut e, layer, _) = legs();
    let refused = cmd::draw_stroke(e.scene(), &layer, 20, stroke(0.0), false);
    assert_eq!(refused, Err(Refused::NoBlock));
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 20, stroke(0.0), true));
    let block = e.scene().active_block(&layer, 20).unwrap().block;
    assert_eq!((block.start, block.visible_length), (20, 1));
    assert_eq!(e.scene().groups[&block.places].name, "legs-2");
    assert_eq!(art(&e, &layer, 20).strokes.len(), 1);
}

#[test]
fn filling_never_makes_a_cel() {
    let (mut e, layer, block) = legs();
    act(&mut e, |s| cmd::add_fill(s, &layer, 6, fill()));
    assert_eq!(e.scene().blocks[&block].cels.len(), 1);
    assert_eq!(art(&e, &layer, 0).fills.len(), 1);
}

#[test]
fn looping_repeats_and_holding_holds() {
    let (mut e, layer, block) = legs();
    let second = run(&mut e, |s| cmd::new_cel(s, &layer, 4));
    act(&mut e, |s| cmd::set_looping(s, &block, true));
    act(&mut e, |s| cmd::resize_block(s, &block, 20));
    let first = e.scene().blocks[&block].cels[0].1.clone();
    let cel = |e: &Editor, f| e.scene().cel_at(&layer, f).cloned();
    assert_eq!(cel(&e, 8), Some(first));
    assert_eq!(cel(&e, 12), Some(second.clone()));
    assert_eq!(cel(&e, 20), None);
    act(&mut e, |s| cmd::set_looping(s, &block, false));
    assert_eq!(cel(&e, 17), Some(second));
}

#[test]
fn copies_share_art_but_not_timing() {
    let (mut e, layer, block) = legs();
    let copy = run(&mut e, |s| cmd::copy_block(s, &block, &layer, 10));
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 12, stroke(0.0), false));
    assert_eq!(art(&e, &layer, 0).strokes.len(), 1, "art is shared");
    run(&mut e, |s| cmd::new_cel(s, &layer, 14));
    act(&mut e, |s| cmd::resize_block(s, &copy, 5));
    let s = e.scene();
    assert_eq!((s.blocks[&block].cels.len(), s.blocks[&block].visible_length), (1, 8));
    let drawing = s.drawing_of(&s.blocks[&block].places).unwrap();
    assert_eq!(s.drawings[drawing].cels.len(), 2, "the new cel joins the shared set");
    // Removing one copy, or both, never deletes art.
    act(&mut e, |s| cmd::remove_block(s, &block));
    act(&mut e, |s| cmd::remove_block(s, &copy));
    assert_eq!(e.scene().cels.len(), 2);
}

#[test]
fn overlapping_blocks_are_rejected_and_change_nothing() {
    let (mut e, layer, block) = legs();
    let before = e.scene().clone();
    let label = e.undo_label().map(str::to_owned);
    assert_eq!(cmd::copy_block(e.scene(), &block, &layer, 7).unwrap_err(), Refused::Overlap);
    let mut twice = Layer::clone(&e.scene().layers[&layer]);
    let other = Id::new("b");
    twice.blocks.push(other.clone());
    let block = Block { start: 7, ..Block::clone(&e.scene().blocks[&block]) };
    let edits = vec![Edit::Block(other, Some(std::sync::Arc::new(block))), Edit::Layer(layer, Some(std::sync::Arc::new(twice)))];
    assert!(e.apply(Transaction::new("Overlap", edits)).is_err());
    assert_eq!(*e.scene(), before);
    assert_eq!(e.undo_label().map(str::to_owned), label);
}

#[test]
fn manual_wires_replace_automatic_ones() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let torso = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "torso", 0));
    let deformer = run(&mut e, |s| cmd::add_layer(s, &Id::root(), "torso deformer"));
    run(&mut e, |s| cmd::add_effect(s, &deformer, Node::new("fx"), 0));
    let (torso, deformer) = (on(&e, &torso), on(&e, &deformer));
    let t = cmd::connect(e.scene(), &torso, &deformer, "image");
    e.apply(t).unwrap();
    let from_torso = |e: &Editor| -> Vec<(Id, Wire)> {
        e.scene().wires.iter().filter(|(_, w)| w.from == torso).map(|(i, w)| (i.clone(), Wire::clone(w))).collect()
    };
    let wires = from_torso(&e);
    assert_eq!(wires.len(), 1, "the torso must not be drawn twice");
    assert!(!wires[0].1.automatic);

    let t = cmd::connect(e.scene(), &deformer, &torso, "image");
    assert!(e.apply(t).is_err(), "a loop is rejected");

    act(&mut e, |s| cmd::disconnect(s, &wires[0].0));
    let wires = from_torso(&e);
    assert!(wires.len() == 1 && wires[0].1.automatic && Some(&wires[0].1.to) == cmd::composite(e.scene(), &Id::root()).as_ref());
}

#[test]
fn a_drag_is_one_undo_step() {
    let (mut e, _, block) = legs();
    let before = e.scene().clone();
    let drag = Id::new("drag");
    for length in 9..40 {
        let t = cmd::resize_block(e.scene(), &block, length).unwrap().merged(&drag);
        e.apply(t).unwrap();
    }
    let after = e.scene().clone();
    assert!(e.undo());
    assert_eq!(*e.scene(), before);
    assert!(e.redo());
    assert_eq!(*e.scene(), after);
}

#[test]
fn invalid_numbers_are_rejected() {
    let (mut e, layer, _) = legs();
    let before = e.scene().clone();
    for bad in [f32::NAN, f32::INFINITY] {
        let t = cmd::draw_stroke(e.scene(), &layer, 0, stroke(bad), false).unwrap();
        assert!(e.apply(t).is_err());
    }
    assert_eq!(*e.scene(), before);
}

#[test]
fn undo_reverses_thousands_of_random_edits() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut pick = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let mut e = Editor::new(Scene::new("Shot", 200));
    let mut history = vec![e.scene().clone()];
    let (mut applied, mut rejected) = (0, 0);
    for _ in 0..2500 {
        let s = e.scene();
        let any = |keys: Vec<&Id>, n: u64| keys.get(n as usize % keys.len().max(1)).map(|id| (*id).clone());
        let layer = any(s.layers.keys().collect(), pick(1000)).unwrap_or(Id::root());
        let block = any(s.blocks.keys().collect(), pick(1000)).unwrap_or(Id::root());
        let wire = any(s.wires.keys().collect(), pick(1000)).unwrap_or(Id::root());
        let group = any(s.groups.keys().collect(), pick(1000)).unwrap();
        let frame = pick(60) as i32;
        let t = match pick(12) {
            0 if s.layers.len() < 12 => cmd::add_group(s, &group, "g").map(|x| x.0),
            1 if s.layers.len() < 12 => cmd::add_layer(s, &group, "legs").map(|x| x.0),
            2 => cmd::add_drawing(s, &layer, frame).map(|x| x.0),
            3 => cmd::resize_block(s, &block, frame),
            4 => cmd::set_looping(s, &block, frame % 2 == 0),
            5 => cmd::new_cel(s, &layer, frame).map(|x| x.0),
            6 | 7 => cmd::draw_stroke(s, &layer, frame, stroke(frame as f32), frame % 3 == 0),
            8 => cmd::copy_block(s, &block, &layer, frame).map(|x| x.0),
            9 if frame % 4 == 0 => cmd::remove_block(s, &block),
            10 => Ok(cmd::connect(s, &layer, &group, "image")),
            11 => cmd::disconnect(s, &wire),
            _ => continue,
        };
        if let Ok(t) = t {
            if e.apply(t).is_ok() {
                applied += 1;
                assert!(e.problems().is_empty());
                history.push(e.scene().clone());
            } else {
                rejected += 1;
                assert_eq!(e.scene(), history.last().unwrap());
            }
        }
    }
    assert!(applied > 500 && rejected > 50, "applied {applied}, rejected {rejected}");
    let last = history.last().unwrap().clone();
    for want in history.iter().rev().skip(1) {
        assert!(e.undo());
        assert_eq!(e.scene(), want);
    }
    assert!(!e.undo());
    while e.redo() {}
    assert_eq!(*e.scene(), last);
}

#[test]
fn a_stroke_can_be_shown_before_it_is_finished() {
    let (e, layer, _) = legs();
    for (frame, auto, new) in [(0, true, false), (3, false, false), (3, true, true), (20, true, true)] {
        let (t, cel) = cmd::cel_for_stroke(e.scene(), &layer, frame, auto).unwrap();
        assert_eq!(!t.edits.is_empty(), new, "{frame} {auto}");
        assert_eq!(e.scene().with(&t).cel_at(&layer, frame), Some(&cel));
        assert_eq!(e.scene().cels.contains_key(&cel), !new);
    }
    assert_eq!(cmd::cel_for_stroke(e.scene(), &layer, 20, false), Err(Refused::NoBlock));
}

#[test]
fn a_drawing_layer_is_one_step_and_modifier_layers_refuse_strokes() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let before = e.scene().clone();
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "arm", 5));
    assert!(e.scene().cel_at(&layer, 5).is_some() && !e.scene().is_same(&before));
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 5, stroke(0.0), false));
    e.undo();
    assert!(e.undo() && !e.undo());
    assert_eq!(*e.scene(), before);

    let modifier = run(&mut e, |s| cmd::add_layer(s, &Id::root(), "lean"));
    run(&mut e, |s| cmd::add_node(s, &modifier, Node::new("core.transform"), 0, 9));
    for frame in [0, 30] {
        assert_eq!(cmd::draw_stroke(e.scene(), &modifier, frame, stroke(0.0), true), Err(Refused::NotADrawing));
    }
}

#[test]
fn generating_lines_again_keeps_the_ones_drawn_by_hand() {
    let mut art = Art { strokes: vec![stroke(0.0), stroke(5.0)], lines: vec![stroke(9.0)], ..Default::default() };
    assert!(!art.lines_are_current());
    art.generate_lines();
    assert!(art.lines_are_current() && art.lines.len() == 3);
    // The mark survives being saved.
    let mut art = Art::read(art.write()).unwrap();
    assert!(art.lines_are_current());
    art.strokes.remove(0);
    assert!(!art.lines_are_current());
    art.generate_lines();
    assert_eq!(art.lines.iter().map(|l| (l.points[0].path.position[0], l.is_generated())).collect::<Vec<_>>(), [(9.0, false), (5.0, true)]);
}

/// What a layer shows first.
fn on(e: &Editor, layer: &Id) -> Id {
    e.scene().placed_on(layer)[0].clone()
}

/// Every connection, by name. Nodes are called by their type, and what is on a
/// layer is called like that.
fn wires(e: &Editor) -> Vec<String> {
    let s = e.scene();
    let drawings: Vec<&Id> = s.blocks.values().map(|b| &b.places).collect();
    let name = |id: &Id| {
        if cmd::is_composite(s, id) {
            return format!("({})", s.groups[&cmd::parent(s, id).unwrap()].name);
        }
        let named = s.layer_of(id).map(|l| &s.layers[l].name).or(s.groups.get(id).map(|g| &g.name));
        named.unwrap_or_else(|| &s.nodes[id].kind).clone()
    };
    let shown = s.wires.values().filter(|w| !drawings.contains(&&cmd::parent(s, &w.from).unwrap()));
    let mut out: Vec<String> = shown.map(|w| format!("{} > {}{}", name(&w.from), name(&w.to), if w.automatic { "" } else { "!" })).collect();
    out.sort();
    out
}
fn names(e: &Editor, group: &Id) -> Vec<String> {
    let s = e.scene();
    s.groups[group].rows.iter().map(|r| s.layers.get(r).map_or_else(|| s.groups[r].name.clone(), |l| l.name.clone())).collect()
}

/// Layers called a, b and c, from front to back.
fn three() -> (Editor, [Id; 3]) {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let ids = ["c", "b", "a"].map(|name| run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), name, 0)));
    let [c, b, a] = ids;
    (e, [a, b, c])
}

#[test]
fn grouping_in_the_graph_groups_rows_on_the_timeline() {
    let (mut e, [a, b, c]) = three();
    let before = e.scene().clone();
    let node = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new("fx"), [5.0, 6.0]));
    act(&mut e, |s| Ok(cmd::connect(s, &b, &node, "image")));
    assert_eq!(wires(&e), ["(Shot) > Shot", "a > (Shot)", "b > fx!", "c > (Shot)", "fx > (Shot)"]);
    let group = run(&mut e, |s| cmd::group_items(s, &[node.clone(), b.clone(), a.clone()], "body"));
    assert_eq!((names(&e, &Id::root()), names(&e, &group)), (vec!["body".into(), "c".into()], vec!["a".to_string(), "b".into()]));
    assert_eq!(wires(&e), ["(Shot) > Shot", "(body) > body", "a > (body)", "b > fx!", "body > (Shot)", "c > (Shot)", "fx > (body)"]);
    assert_eq!(e.scene().nodes[&node].position, Some([5.0, 6.0]));

    // Things in different groups can't be grouped, and a drawing's parts can't.
    let refused = |s: &Scene, ids: &[Id]| cmd::group_items(s, ids, "x").unwrap_err();
    assert_eq!(refused(e.scene(), &[a.clone(), c.clone()]), Refused::NotHere);
    let drawing = e.scene().blocks[&e.scene().layers[&a].blocks[0]].places.clone();
    assert_eq!(refused(e.scene(), &e.scene().groups[&drawing].nodes), Refused::NotHere);
    let grouped = wires(&e);

    let (t, inside) = cmd::ungroup(e.scene(), &group).unwrap();
    e.apply(t).unwrap();
    assert_eq!(inside, [on(&e, &a), on(&e, &b), node]);
    assert_eq!(wires(&e), ["(Shot) > Shot", "a > (Shot)", "b > fx!", "c > (Shot)", "fx > (Shot)"]);
    assert_eq!(grouped.len(), 7);
    assert_eq!(names(&e, &Id::root()), ["a", "b", "c"]);
    for _ in 0..4 {
        assert!(e.undo());
    }
    assert_eq!(*e.scene(), before);
}

#[test]
fn a_node_can_be_put_into_a_connection_and_taken_out() {
    let (mut e, [a, ..]) = three();
    let one = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new("one"), [0.0; 2]));
    let composite = cmd::composite(e.scene(), &Id::root()).unwrap();
    act(&mut e, |s| cmd::insert(s, &one, &a, &composite));
    let two = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new("two"), [0.0; 2]));
    act(&mut e, |s| cmd::insert(s, &two, &a, &one));
    assert_eq!(wires(&e), ["(Shot) > Shot", "a > two!", "b > (Shot)", "c > (Shot)", "one > (Shot)", "two > one!"]);
    act(&mut e, |s| cmd::remove_items(s, std::slice::from_ref(&two), true));
    assert_eq!(wires(&e), ["(Shot) > Shot", "a > one!", "b > (Shot)", "c > (Shot)", "one > (Shot)"]);
    act(&mut e, |s| cmd::set_param(s, &one, "x", json::Value::float(2.5)));
    act(&mut e, |s| cmd::set_param(s, &one, "x", json::Value::float(3.5)));
    assert_eq!(e.scene().nodes[&one].params, [("x".to_string(), json::Value::float(3.5))]);
    act(&mut e, |s| cmd::rename(s, &a, "arm"));
    assert_eq!(names(&e, &Id::root())[0], "arm");
}

#[test]
fn duplicates_keep_their_connections_and_share_drawings() {
    let (mut e, [a, b, _]) = three();
    let node = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new("fx"), [5.0, 6.0]));
    let composite = cmd::composite(e.scene(), &Id::root()).unwrap();
    act(&mut e, |s| cmd::insert(s, &node, &b, &composite));
    let group = run(&mut e, |s| cmd::group_items(s, &[b.clone(), node.clone()], "body"));
    let (t, copies) = cmd::duplicate(e.scene(), &[group.clone(), a]).unwrap();
    e.apply(t).unwrap();
    assert_eq!(names(&e, &Id::root()), ["a copy", "a", "body copy", "body", "c"]);
    let copy = &e.scene().groups[&copies[0]];
    assert!(copy.rows[0] != b && copy.nodes[0] != node);
    assert_eq!(names(&e, &copies[0]), ["b"]);
    assert_eq!(wires(&e).iter().filter(|w| *w == "b > fx!").count(), 2);
    assert_eq!(e.scene().cel_at(&copy.rows[0], 0), e.scene().cel_at(&b, 0));
    act(&mut e, |s| cmd::remove_items(s, &[group], false));
    assert_eq!(names(&e, &Id::root()), ["a copy", "a", "body copy", "c"]);
    assert!(!e.scene().layers.contains_key(&b) && !e.scene().nodes.contains_key(&node));
}

#[test]
fn a_group_shows_one_thing_and_new_rows_go_to_its_composite() {
    let (mut e, [a, ..]) = three();
    let root = Id::root();
    let composite = cmd::composite(e.scene(), &root).unwrap();
    // Effects after the composite change everything, and rows still go before it.
    let fade = run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new("fade"), [0.0; 2]));
    assert!(!e.scene().wires.values().any(|w| w.from == fade));
    act(&mut e, |s| Ok(cmd::connect(s, &composite, &fade, "image")));
    run(&mut e, |s| cmd::add_drawing_layer(s, &root, "d", 0));
    assert_eq!(wires(&e), ["(Shot) > fade!", "a > (Shot)", "b > (Shot)", "c > (Shot)", "d > (Shot)", "fade > Shot"]);
    // A second one joins two layers, and takes their place.
    let both = run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new(cmd::COMPOSITE), [0.0; 2]));
    act(&mut e, |s| Ok(cmd::connect(s, &a, &both, "image")));
    assert!(e.scene().wires.values().any(|w| w.from == both && w.to == composite && w.automatic));
    act(&mut e, |s| cmd::remove_items(s, std::slice::from_ref(&both), false));
    assert!(wires(&e).contains(&"a > (Shot)".to_string()));

    // The output has one input. Connecting something else replaces it.
    act(&mut e, |s| cmd::set_positions(s, &[], Some((&root, [500.0, 40.0]))));
    act(&mut e, |s| Ok(cmd::connect(s, &a, &root, "image")));
    assert_eq!(e.scene().wires.values().filter(|w| w.to == root).count(), 1);
    // A new layer always shows, so then it brings its own composite.
    let new = run(&mut e, |s| cmd::add_drawing_layer(s, &root, "e", 0));
    let second = cmd::composite(e.scene(), &root).unwrap();
    assert!(second != composite && cmd::feeds(e.scene(), &on(&e, &a), &second) && cmd::feeds(e.scene(), &on(&e, &new), &root));
    assert_eq!(e.scene().nodes[&second].position, Some([500.0, 40.0]));
    // Unless the output was cut on purpose.
    act(&mut e, |s| cmd::remove_items(s, &[second], false));
    run(&mut e, |s| cmd::add_drawing_layer(s, &root, "f", 0));
    assert!(!e.scene().wires.values().any(|w| w.to == root));
}

#[test]
fn an_effect_has_one_input_and_what_was_there_goes_back() {
    let (mut e, [a, b, c]) = three();
    let root = Id::root();
    let fade = run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new("fade"), [0.0; 2]));
    act(&mut e, |s| Ok(cmd::connect(s, &a, &fade, "image")));
    act(&mut e, |s| Ok(cmd::connect(s, &b, &fade, "image")));
    assert_eq!(wires(&e), ["(Shot) > Shot", "a > (Shot)", "b > fade!", "c > (Shot)", "fade > (Shot)"]);
    // A composite in front of it joins several.
    let both = run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new(cmd::COMPOSITE), [0.0; 2]));
    act(&mut e, |s| cmd::insert(s, &both, &b, &fade));
    act(&mut e, |s| Ok(cmd::connect(s, &c, &both, "image")));
    let into = |e: &Editor, to: &Id| e.scene().wires.values().filter(|w| w.to == *to).count();
    assert_eq!((into(&e, &both), into(&e, &fade)), (2, 1));
    // Replacing that composite puts it back in the picture too.
    act(&mut e, |s| Ok(cmd::connect(s, &a, &fade, "image")));
    assert!(cmd::feeds(e.scene(), &both, &root) && !cmd::feeds(e.scene(), &both, &fade));
    // Inputs of another kind have their own wire.
    act(&mut e, |s| Ok(cmd::connect(s, &c, &fade, "amount")));
    assert_eq!(into(&e, &fade), 2);
}

#[test]
fn nodes_that_share_a_layer_have_wires_of_their_own() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let root = Id::root();
    let legs = run(&mut e, |s| cmd::add_drawing_layer(s, &root, "legs", 0));
    let first = on(&e, &legs);
    let fade = run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new("fade"), [0.0; 2]));
    act(&mut e, |s| Ok(cmd::connect(s, &first, &fade, "image")));
    let into = |e: &Editor, to: &Id| {
        let mut all: Vec<Id> = e.scene().wires.values().filter(|w| w.to == *to).map(|w| w.from.clone()).collect();
        all.sort();
        all
    };
    let sorted = |ids: &[&Id]| {
        let mut all: Vec<Id> = ids.iter().map(|id| (*id).clone()).collect();
        all.sort();
        all
    };
    // A new drawing starts out where the one before it goes. They can share the
    // input, since only one of them shows.
    run(&mut e, |s| cmd::add_drawing(s, &legs, 10));
    let second = e.scene().placed_on(&legs)[1].clone();
    assert_eq!(into(&e, &fade), sorted(&[&first, &second]));
    // After that, each can go somewhere else.
    let composite = cmd::composite(e.scene(), &root).unwrap();
    act(&mut e, |s| Ok(cmd::connect(s, &second, &composite, "image")));
    act(&mut e, |s| {
        let wire = s.wires.iter().find(|(_, w)| w.from == second && w.to == fade).unwrap().0.clone();
        cmd::disconnect(s, &wire)
    });
    assert_eq!((into(&e, &fade), into(&e, &composite)), (sorted(&[&first]), sorted(&[&fade, &second])));
    act(&mut e, |s| Ok(cmd::connect(s, &second, &fade, "image")));
    assert_eq!(into(&e, &fade), sorted(&[&first, &second]));
    let other = run(&mut e, |s| cmd::add_drawing_layer(s, &root, "arm", 0));
    act(&mut e, |s| Ok(cmd::connect(s, &other, &fade, "image")));
    assert_eq!(into(&e, &fade), sorted(&[&on(&e, &other)]), "something from another layer takes their place");
    e.undo();

    // Two effects on one layer: the second also starts out like the first.
    let effects = run(&mut e, |s| cmd::add_layer(s, &root, "effects"));
    run(&mut e, |s| cmd::add_node(s, &effects, Node::new("one"), 0, 5));
    act(&mut e, |s| Ok(cmd::connect(s, &other, &effects, "image")));
    run(&mut e, |s| cmd::add_node(s, &effects, Node::new("two"), 10, 5));
    let [one, two] = e.scene().placed_on(&effects).into_iter().cloned().collect::<Vec<_>>().try_into().unwrap();
    let arm = on(&e, &other);
    assert_eq!((into(&e, &one), into(&e, &two)), (vec![arm.clone()], vec![arm.clone()]));
    // Taking one out leaves the way through the other, and the last one closes it.
    let before = e.scene().clone();
    act(&mut e, |s| cmd::remove_items(s, std::slice::from_ref(&two), true));
    assert!(!into(&e, &composite).contains(&arm) && into(&e, &composite).contains(&one));
    act(&mut e, |s| cmd::remove_items(s, std::slice::from_ref(&one), true));
    assert!(into(&e, &composite).contains(&arm) && !e.scene().layers.contains_key(&effects), "an empty layer goes too");
    e.undo();
    e.undo();
    assert_eq!(*e.scene(), before);
    // Moving one to another layer takes its wires along. A copy gets new ones.
    let last = run(&mut e, |s| cmd::add_layer(s, &root, "last"));
    let block = e.scene().layers[&effects].blocks[1].clone();
    act(&mut e, |s| cmd::move_blocks(s, &[(block.clone(), 10, last.clone())]));
    assert_eq!((on(&e, &last), into(&e, &two)), (two.clone(), vec![arm]));
    let new = run(&mut e, |s| cmd::copy_block(s, &block, &effects, 20));
    let copy = e.scene().blocks[&new].places.clone();
    assert!(copy != two && into(&e, &copy) == into(&e, &one));
}
