use studio_model::commands as cmd;
use studio_model::*;

fn run<T>(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<(Transaction, T), cmd::Refused>) -> T {
    let (t, value) = f(e.scene()).unwrap();
    e.apply(t).unwrap();
    assert!(e.problems().is_empty());
    value
}
fn act(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<Transaction, cmd::Refused>) {
    run(e, |s| Ok((f(s)?, ())));
}
fn blocks(e: &Editor, layer: &Id) -> Vec<(i32, i32)> {
    let s = e.scene();
    s.layers[layer].blocks.iter().map(|b| (s.blocks[b].start, s.blocks[b].end())).collect()
}
/// What a layer shows first.
fn on(e: &Editor, layer: &Id) -> Id {
    e.scene().placed_on(layer)[0].clone()
}
/// What the image of something goes to.
fn next(e: &Editor, from: &Id) -> Vec<Id> {
    e.scene().wires.values().filter(|w| w.from == *from).map(|w| w.to.clone()).collect()
}

#[test]
fn a_node_from_the_graph_becomes_blocks_on_one_layer_and_goes_back() {
    let mut e = Editor::new(Scene::new("Shot", 100));
    let root = Id::root();
    let back = run(&mut e, |s| cmd::add_drawing_layer(s, &root, "back", 0));
    let front = run(&mut e, |s| cmd::add_drawing_layer(s, &root, "front", 0));
    let composite = cmd::composite(e.scene(), &root).unwrap();
    let node = run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new("core.transform"), [5.0, 6.0]));
    assert_eq!(e.scene().nodes[&node].always_active, Some(true));
    act(&mut e, |s| cmd::insert(s, &node, &back, &composite));
    act(&mut e, |s| cmd::add_keys(s, &node, &[("x", 1.0)], 30));

    let layer = run(&mut e, |s| cmd::place(s, &node, Some(&front), "transform", 20, 24));
    // Just in front of what it changes, so that nothing changes places.
    assert_eq!(e.scene().groups[&root].rows, [front.clone(), layer.clone(), back.clone()]);
    assert!(!e.scene().groups[&root].nodes.contains(&node));
    assert_eq!((next(&e, &on(&e, &back)), next(&e, &node)), (vec![node.clone()], vec![composite.clone()]));
    assert_eq!((blocks(&e, &layer), e.scene().nodes[&node].position), (vec![(20, 44)], Some([5.0, 6.0])));
    assert_eq!(e.scene().nodes[&node].keys["x"][0].frame, 10);
    // It is active around its blocks, and goes on from the one before.
    let local = |e: &Editor, frame| e.scene().active_block(&layer, frame).map(|a| a.local);
    assert_eq!([0, 25, 60].map(|f| local(&e, f)), [Some(-20), Some(5), Some(40)]);

    // Again on the same layer, wherever that is and whatever is selected.
    assert_eq!(run(&mut e, |s| cmd::place(s, &node, Some(&front), "", 60, 5)), layer);
    assert_eq!(run(&mut e, |s| cmd::place(s, &node, None, "", 50, 5)), layer);
    assert_eq!(blocks(&e, &layer), [(20, 44), (60, 84), (50, 60)]);
    assert_eq!(local(&e, 65), Some(5));
    assert!(cmd::place(e.scene(), &node, None, "", 70, 5).is_err());
    // On another layer it is a node of its own.
    let other = run(&mut e, |s| cmd::add_layer(s, &root, "other"));
    let block = e.scene().blocks[&e.scene().layers[&layer].blocks[0]].as_ref().clone();
    run(&mut e, |s| cmd::paste_blocks(s, &[(block, other.clone())]));
    assert_eq!(cmd::layers_with(e.scene(), &node), std::slice::from_ref(&layer));
    assert_eq!(blocks(&e, &other), [(20, 44)]);

    act(&mut e, |s| cmd::set_always_active(s, &layer, false));
    assert_eq!((local(&e, 0), cmd::always_active(e.scene(), &layer)), (None, Some(false)));
    act(&mut e, |s| cmd::set_always_active(s, &layer, true));
    let all = e.scene().layers[&layer].blocks.clone();
    act(&mut e, |s| cmd::remove_blocks(s, &all[1..]));
    assert!(!e.scene().groups[&root].nodes.contains(&node));
    act(&mut e, |s| cmd::remove_blocks(s, &all[..1]));
    assert!(e.scene().groups[&root].nodes.contains(&node));
    assert_eq!((next(&e, &on(&e, &back)), next(&e, &node)), (vec![node.clone()], vec![composite]));
    assert_eq!((e.scene().nodes[&node].keys["x"][0].frame, e.scene().nodes[&node].position), (30, Some([5.0, 6.0])));
}

#[test]
fn an_empty_layer_takes_a_node_and_drawings_can_be_placed_again() {
    let mut e = Editor::new(Scene::new("Shot", 40));
    let root = Id::root();
    let a = run(&mut e, |s| cmd::add_drawing_layer(s, &root, "a", 0));
    let empty = run(&mut e, |s| cmd::add_layer(s, &root, "empty"));
    let node = run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new("core.blur"), [0.0; 2]));
    assert_eq!(run(&mut e, |s| cmd::place(s, &node, Some(&empty), "", 0, 10)), empty);
    // It wasn't connected, so it isn't now either.
    assert!(next(&e, &node).is_empty());
    let drawing = e.scene().blocks[&e.scene().layers[&a].blocks[0]].places.clone();
    act(&mut e, |s| cmd::resize_block(s, &s.layers[&a].blocks[0], 6));
    run(&mut e, |s| cmd::place(s, &drawing, None, "", 37, 10));
    assert_eq!(blocks(&e, &a), [(0, 6), (37, 40)]);
    assert_eq!(e.scene().cel_at(&a, 0), e.scene().cel_at(&a, 38));
    let composite = cmd::composite(e.scene(), &root).unwrap();
    assert!(cmd::place(e.scene(), &composite, None, "", 0, 10).is_err());
    // Effects made on the timeline are only active in their blocks.
    let layer = run(&mut e, |s| cmd::add_layer(s, &root, "b"));
    run(&mut e, |s| cmd::add_node(s, &layer, Node::new("core.blur"), 5, 5));
    assert!(e.scene().active_block(&layer, 0).is_none());
    let copy = run(&mut e, |s| cmd::duplicate(s, std::slice::from_ref(&layer)))[0].clone();
    let shown = |e: &Editor, l: &Id| e.scene().active_block(l, 6).unwrap().block.places.clone();
    assert_ne!(shown(&e, &layer), shown(&e, &copy));
}

#[test]
fn sounds_go_on_any_layer_and_are_saved() {
    let mut e = Editor::new(Scene::new("Shot", 40));
    let a = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 0));
    let b = run(&mut e, |s| cmd::add_layer(s, &Id::root(), "b"));
    let sound = Sound::new("steps", "sounds/steps.wav", 0, 20);
    act(&mut e, |s| cmd::add_sound(s, &a, sound.clone()));
    assert!(cmd::add_sound(e.scene(), &a, Sound::new("x", "x", 19, 5)).is_err());
    act(&mut e, |s| cmd::change_sounds(s, &[(Sound { start: 5, from: 3, volume: 0.5, ..sound.clone() }, b.clone())]));
    let (layer, found) = cmd::sound(e.scene(), &sound.id).unwrap();
    assert_eq!((layer, found.start, found.end()), (&b, 5, 25));
    assert!(cmd::change_sounds(e.scene(), &[(Sound { length: 0, ..found.clone() }, b.clone())]).is_err());
    let dir = std::env::temp_dir().join(format!("studio-place-{}", Id::new("t")));
    store::save_scene(&dir, e.scene(), None).unwrap();
    assert_eq!(&store::load_scene(&dir, &e.scene().info.id).unwrap().value, e.scene());
    std::fs::remove_dir_all(&dir).unwrap();
    act(&mut e, |s| cmd::remove_sounds(s, std::slice::from_ref(&sound.id)));
    assert!(cmd::sound(e.scene(), &sound.id).is_none());
    e.undo();
    assert!(cmd::sound(e.scene(), &sound.id).is_some());
}

#[test]
fn drawings_from_the_graph_show_everywhere_until_they_are_placed() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let root = Id::root();
    let brush = run(&mut e, |s| cmd::add_free_drawing(s, &root, Node::new(cmd::STROKE), None));
    let group = run(&mut e, |s| cmd::add_free_preset(s, &root, &Preset::drawing_id(), "legs", None));
    // They aren't on the timeline, but in the picture.
    assert!(e.scene().layers.is_empty() && e.scene().groups[&root].rows.is_empty());
    let composite = cmd::composite(e.scene(), &root).unwrap();
    assert_eq!((next(&e, &brush), next(&e, &group)), (vec![composite.clone()], vec![composite.clone()]));
    let inner = e.scene().main_node(&group).unwrap().clone();
    let fill = e.scene().nodes_in(&group).into_iter().find(|n| e.scene().nodes[*n].kind == cmd::FILL).unwrap().clone();
    let cel = |e: &Editor, id: &Id, frame| e.scene().effect_at(id, frame).and_then(|f| f.cel.cloned());
    let own = cel(&e, &brush, 0);
    assert!(own.is_some() && (0..48).all(|f| cel(&e, &brush, f) == own));
    // The parts of a drawing share it.
    assert!(cel(&e, &inner, 7).is_some() && cel(&e, &inner, 7) == cel(&e, &fill, 30) && cel(&e, &inner, 7) != own);
    assert_eq!((e.scene().whole(&inner), e.scene().whole(&brush)), (&group, &brush));

    for item in [&brush, &group] {
        let node = e.scene().main_node(item).unwrap().clone();
        let before = cel(&e, &node, 0);
        act(&mut e, |s| cmd::add_keys(s, &node, &[("x", 1.0)], 20));
        let layer = run(&mut e, |s| cmd::place(s, item, None, "ink", 10, 5));
        assert_eq!(blocks(&e, &layer), [(10, 15)]);
        assert_eq!([9, 10, 14, 15].map(|f| e.scene().cel_at(&layer, f).cloned()), [None, before.clone(), before.clone(), None]);
        assert_eq!(e.scene().nodes[&node].keys["x"][0].frame, 10);
        // More drawings follow as on any layer, and are made in the same way.
        act(&mut e, |s| cmd::resize_block(s, &s.layers[&layer].blocks[0], 10));
        let second = run(&mut e, |s| cmd::cel_for_stroke(s, &layer, 16, true));
        assert_ne!(Some(&second), before.as_ref());
        run(&mut e, |s| cmd::add_drawing(s, &layer, 30));
        assert_eq!(e.scene().nodes.contains_key(e.scene().placed_on(&layer)[1]), e.scene().nodes.contains_key(item));
        // Without its last block, it is back in the graph with both.
        let block = e.scene().layers[&layer].blocks[0].clone();
        act(&mut e, |s| cmd::remove_blocks(s, &[block]));
        assert!(cmd::is_free(e.scene(), item));
        assert_eq!((cel(&e, &node, 40), e.scene().nodes[&node].keys["x"][0].frame), (before, 20));
        assert_eq!(e.scene().drawings[e.scene().drawing_of(item).unwrap()].cels.len(), 2);
    }
    // A drawing that was made on the timeline doesn't end up on every frame.
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &root, "a", 3));
    let (drawing, block) = (on(&e, &layer), e.scene().layers[&layer].blocks[0].clone());
    act(&mut e, |s| cmd::remove_blocks(s, &[block]));
    assert!(cmd::parent(e.scene(), &drawing).is_none());

    // A Fill that gets its timing from a Brush in the graph shows with it.
    let fill = run(&mut e, |s| cmd::add_free_drawing(s, &root, Node::new(cmd::FILL), None));
    act(&mut e, |s| cmd::connect_value(s, &brush, TIMING, &fill, TIMING));
    assert_eq!((cel(&e, &fill, 5), e.scene().nodes[&fill].drawing.is_none()), (cel(&e, &brush, 5), true));
    // Copies, groups and files keep them.
    let copy = run(&mut e, |s| cmd::duplicate(s, std::slice::from_ref(&group)))[0].clone();
    assert!(cmd::is_free(e.scene(), &copy));
    let both = run(&mut e, |s| cmd::group_items(s, &[group.clone(), copy.clone()], "both"));
    assert!(cmd::is_free(e.scene(), &both) && e.scene().whole(&inner) == &both);
    let dir = std::env::temp_dir().join(format!("studio-free-{}", Id::new("t")));
    store::save_scene(&dir, e.scene(), None).unwrap();
    assert_eq!(&store::load_scene(&dir, &e.scene().info.id).unwrap().value, e.scene());
    std::fs::remove_dir_all(&dir).unwrap();
    run(&mut e, |s| cmd::ungroup(s, &both));
    assert!(cmd::is_free(e.scene(), &group) && !e.scene().groups.contains_key(&both));
}
