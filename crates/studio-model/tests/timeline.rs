use studio_model::commands::{self as cmd, Place, Refused};
use studio_model::*;

fn run<T>(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<(Transaction, T), Refused>) -> T {
    let (t, out) = f(e.scene()).unwrap();
    e.apply(t).unwrap();
    out
}
fn act(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<Transaction, Refused>) {
    let t = f(e.scene()).unwrap();
    e.apply(t).unwrap();
}
fn editor() -> Editor {
    Editor::new(Scene::new("Shot", 48))
}
fn block(e: &Editor, layer: &Id, i: usize) -> Id {
    e.scene().layers[layer].blocks[i].clone()
}

/// A layer with a drawing block on frames 10 to 19, and cels at 10, 13 and 16.
fn walk(e: &mut Editor) -> (Id, Id) {
    let layer = run(e, |s| cmd::add_drawing_layer(s, &Id::root(), "legs", 10));
    let id = block(e, &layer, 0);
    act(e, |s| cmd::resize_block(s, &id, 10));
    for frame in [13, 16] {
        run(e, |s| cmd::new_cel(s, &layer, frame));
    }
    (layer, id)
}
fn shown(e: &Editor, layer: &Id) -> Vec<Option<String>> {
    let s = e.scene();
    (0..s.info.length).map(|f| s.cel_at(layer, f).map(|c| s.cels[c].name.clone())).collect()
}

/// An effect layer, and its node.
fn effect(e: &mut Editor) -> (Id, Id) {
    let layer = run(e, |s| cmd::add_layer(s, &Id::root(), "opacity"));
    let id = run(e, |s| cmd::add_effect(s, &layer, Node::new("core.opacity"), 20));
    let node = e.scene().blocks[&id].places.clone();
    (layer, node)
}
fn frames(e: &Editor, node: &Id, name: &str) -> Vec<(i32, f32)> {
    e.scene().nodes[node].keys.get(name).into_iter().flatten().map(|k| (k.frame, k.value)).collect()
}

/// What a layer shows first.
fn on(e: &Editor, layer: &Id) -> Id {
    e.scene().placed_on(layer)[0].clone()
}

#[test]
fn blocks_move_between_frames_and_layers_but_never_overlap() {
    let mut e = editor();
    let (legs, a) = walk(&mut e);
    let other = run(&mut e, |s| cmd::add_layer(s, &Id::root(), "other"));
    act(&mut e, |s| cmd::move_blocks(s, &[(a.clone(), 3, legs.clone())]));
    assert_eq!(e.scene().blocks[&a].start, 3);
    act(&mut e, |s| cmd::move_blocks(s, &[(a.clone(), 5, other.clone())]));
    assert!(e.scene().layers[&legs].blocks.is_empty() && e.scene().layers[&other].blocks == [a.clone()]);

    let copy = Block { start: 20, ..Block::clone(&e.scene().blocks[&a]) };
    let ids = run(&mut e, |s| cmd::paste_blocks(s, &[(copy.clone(), other.clone())]));
    assert_eq!(e.scene().cel_at(&other, 20), e.scene().cel_at(&other, 5));
    let early = cmd::paste_blocks(e.scene(), &[(Block { start: 14, ..copy }, other.clone())]).unwrap_err();
    assert_eq!(early, Refused::Overlap);
    // Two that move together can use each other's old place.
    act(&mut e, |s| cmd::move_blocks(s, &[(a.clone(), 15, other.clone()), (ids[0].clone(), 30, other.clone())]));

    let (fade, _) = effect(&mut e);
    assert_eq!(cmd::move_blocks(e.scene(), &[(a.clone(), 0, fade)]).unwrap_err(), Refused::Mixed);
    act(&mut e, |s| cmd::remove_blocks(s, &[a.clone(), ids[0].clone()]));
    assert!(e.scene().layers[&other].blocks.is_empty() && !e.scene().blocks.contains_key(&a));
    while e.undo() {}
    assert_eq!(e.scene().layers.len(), 0);
}

#[test]
fn trimming_keeps_what_is_on_each_frame() {
    let mut e = editor();
    let (legs, a) = walk(&mut e);
    let before = shown(&e, &legs);
    act(&mut e, |s| cmd::trim_start(s, &a, 14));
    let after = shown(&e, &legs);
    assert!(after[..14].iter().all(Option::is_none) && after[14..] == before[14..]);
    act(&mut e, |s| cmd::trim_start(s, &a, 8));
    assert_eq!(shown(&e, &legs)[14..], before[14..]);
    assert_eq!(cmd::trim_start(e.scene(), &a, 20).unwrap_err(), Refused::TooShort);

    // Keyframes stay on their frames too.
    let (fade, node) = effect(&mut e);
    act(&mut e, |s| cmd::add_keys(s, &node, &[("opacity", 0.5)], 12));
    let id = block(&e, &fade, 0);
    act(&mut e, |s| cmd::trim_start(s, &id, 10));
    assert_eq!(frames(&e, &node, "opacity"), [(2, 0.5)]);
}

#[test]
fn cels_can_be_retimed_and_removed() {
    let mut e = editor();
    let (legs, a) = walk(&mut e);
    act(&mut e, |s| cmd::move_cel(s, &a, 3, 5));
    act(&mut e, |s| cmd::move_cel(s, &a, 5, 99));
    assert_eq!(e.scene().blocks[&a].cels.iter().map(|c| c.0).collect::<Vec<_>>(), [0, 5, 6]);
    act(&mut e, |s| cmd::remove_cel(s, &legs, 15));
    assert_eq!(shown(&e, &legs)[15], shown(&e, &legs)[10]);
    let second = shown(&e, &legs)[17].clone();
    act(&mut e, |s| cmd::remove_cel(s, &legs, 10));
    assert_eq!(shown(&e, &legs)[10], second);
    assert_eq!(e.scene().cels.len(), 3, "cels are never deleted");
    act(&mut e, |s| cmd::remove_cel(s, &legs, 10));
    assert!(e.scene().blocks.is_empty());
}

#[test]
fn a_unique_block_has_its_own_drawings() {
    let mut e = editor();
    let (legs, a) = walk(&mut e);
    let copy = Block { start: 30, ..Block::clone(&e.scene().blocks[&a]) };
    let ids = run(&mut e, |s| cmd::paste_blocks(s, &[(copy, legs.clone())]));
    act(&mut e, |s| cmd::make_unique(s, &ids[0]));
    let s = e.scene();
    let (old, new) = (&s.blocks[&a], &s.blocks[&ids[0]]);
    assert!(old.places != new.places && s.drawing_of(&old.places) != s.drawing_of(&new.places));
    assert!(old.cels.iter().zip(&new.cels).all(|(a, b)| a.0 == b.0 && a.1 != b.1 && s.cels[&a.1].art == s.cels[&b.1].art));
    assert_eq!(s.groups[&new.places].name, "legs-2");
    // Its parts are wired like the originals.
    let composite = cmd::composite(s, &new.places).unwrap();
    assert_eq!(s.wires.values().filter(|w| w.to == composite && w.is_image()).count(), 3);
}

#[test]
fn rows_can_be_reordered_and_moved_into_groups() {
    let mut e = editor();
    let root = Id::root();
    let [c, b, a] = ["c", "b", "a"].map(|n| run(&mut e, |s| cmd::add_drawing_layer(s, &root, n, 0)));
    let group = run(&mut e, |s| cmd::add_group(s, &root, "group"));
    let rows = |e: &Editor, g: &Id| e.scene().groups[g].rows.clone();
    act(&mut e, |s| cmd::move_row(s, &c, &Place::Above(a.clone())));
    assert_eq!(rows(&e, &root), [group.clone(), c.clone(), a.clone(), b.clone()]);
    act(&mut e, |s| cmd::move_row(s, &c, &Place::Below(b.clone())));
    assert_eq!(rows(&e, &root), [group.clone(), a.clone(), b.clone(), c.clone()]);
    act(&mut e, |s| cmd::move_row(s, &b, &Place::Into(group.clone())));
    act(&mut e, |s| cmd::move_row(s, &a, &Place::Below(b.clone())));
    assert_eq!((rows(&e, &group), rows(&e, &root)), (vec![b.clone(), a.clone()], vec![group.clone(), c]));
    // They go to the group's own composite.
    let composite = cmd::composite(e.scene(), &group).unwrap();
    assert_eq!(e.scene().wires.values().filter(|w| w.to == composite).count(), 2);
    assert!(cmd::feeds(e.scene(), &on(&e, &a), &root));
    assert_eq!(cmd::move_row(e.scene(), &group, &Place::Above(a)).unwrap_err(), Refused::NotHere);
}

#[test]
fn effects_fill_the_free_space_and_can_be_animated() {
    let mut e = editor();
    let (fade, node) = effect(&mut e);
    let first = block(&e, &fade, 0);
    assert_eq!((e.scene().blocks[&first].start, e.scene().blocks[&first].end()), (0, 48));
    act(&mut e, |s| cmd::resize_block(s, &first, 10));
    let second = run(&mut e, |s| cmd::add_effect(s, &fade, Node::new("core.transform"), 30));
    assert_eq!((e.scene().blocks[&second].start, e.scene().blocks[&second].end()), (10, 48));
    assert_eq!(cmd::add_effect(e.scene(), &fade, Node::new("core.opacity"), 5).unwrap_err(), Refused::Overlap);

    // Settings are constant until they get a key.
    act(&mut e, |s| cmd::set_values(s, &node, &[("opacity", 0.8)], Some(4)));
    assert_eq!(frames(&e, &node, "opacity"), []);
    act(&mut e, |s| cmd::add_keys(s, &node, &[("opacity", 0.8)], 0));
    act(&mut e, |s| cmd::set_values(s, &node, &[("opacity", 0.2)], Some(8)));
    assert_eq!(frames(&e, &node, "opacity"), [(0, 0.8), (8, 0.2)]);
    assert_eq!(cmd::set_values(e.scene(), &node, &[("opacity", 0.2)], None).unwrap_err(), Refused::NotActive);
    let at = |e: &Editor, f| e.scene().effect_at(&fade, f).unwrap().node.animated("opacity", When::plain(f as f32));
    assert!((at(&e, 4).unwrap() - 0.5).abs() < 1e-6);

    act(&mut e, |s| cmd::set_ease(s, &[(node.clone(), 0)], None, Ease::Hold));
    assert_eq!(at(&e, 7), Some(0.8));
    act(&mut e, |s| cmd::move_keys(s, &[(node.clone(), 0)], 8, true));
    assert_eq!(frames(&e, &node, "opacity"), [(0, 0.8), (8, 0.8)]);
    act(&mut e, |s| cmd::move_keys(s, &[(node.clone(), 0), (node.clone(), 8)], -3, false));
    assert_eq!(frames(&e, &node, "opacity"), [(-3, 0.8), (5, 0.8)]);
    act(&mut e, |s| cmd::remove_keys(s, &[(node.clone(), -3)], None));
    act(&mut e, |s| cmd::set_values(s, &node, &[("opacity", 0.3)], Some(5)));
    // The last key leaves its value behind.
    act(&mut e, |s| cmd::remove_keys(s, &[(node.clone(), 5)], Some("opacity")));
    let left = &e.scene().nodes[&node];
    assert!(left.keys.is_empty() && left.params == [("opacity".to_string(), json::Value::float(0.3))]);
    act(&mut e, |s| cmd::set_length(s, 100));
    assert_eq!((e.scene().info.length, cmd::set_length(e.scene(), 0).unwrap_err()), (100, Refused::TooShort));
}

/// A node that times the drawing of `walk`, with a list like the one Lip-Sync saves.
fn timed(e: &mut Editor, layer: &Id, list: &str) -> Id {
    let group = e.scene().blocks[&block(e, layer, 0)].places.clone();
    let node = run(e, |s| cmd::add_timing(s, &group, Node::new("core.lipSync")));
    act(e, |s| cmd::set_param(s, &node, TIMING, json::parse(list).unwrap()));
    node
}

#[test]
fn a_node_can_pick_the_drawings_by_name() {
    let mut e = editor();
    let (layer, _) = walk(&mut e);
    let group = e.scene().blocks[&block(&e, &layer, 0)].places.clone();
    // As long as it has nothing to say, the block's own drawings show.
    let node = run(&mut e, |s| cmd::add_timing(s, &group, Node::new("core.lipSync")));
    assert_eq!(shown(&e, &layer)[10], Some("legs-1-1".into()));
    act(&mut e, |s| cmd::remove_items(s, &[node], false));
    timed(&mut e, &layer, r#"[[0, "X"], [12, "legs-1-3"], [15, "A"], [17, "legs-1-3"]]"#);
    let now = shown(&e, &layer);
    let third = Some("legs-1-3".to_string());
    assert_eq!([&now[11], &now[12], &now[14], &now[15], &now[17], &now[19], &now[20]], [&None, &third, &third, &None, &third, &third, &None]);

    // Drawing where a drawing is missing makes it, and it shows wherever its name comes up.
    let ink = || Color::Fixed { space: "linear-srgb".into(), rgba: [0.0; 4] };
    let dot = || Stroke { id: Id::new("s"), color: ink(), points: vec![StrokePoint { width: 1.0, ..Default::default() }], pencil: None, brush: vec![], extra: vec![] };
    assert_eq!(cmd::draw_stroke(e.scene(), &layer, 15, dot(), false).unwrap_err(), Refused::NotDrawn("A".into()));
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 15, dot(), true));
    assert_eq!(shown(&e, &layer)[16], Some("A".into()));
    let count = e.scene().cels.len();
    act(&mut e, |s| cmd::draw_stroke(s, &layer, 16, dot(), true));
    assert_eq!(e.scene().cels.len(), count);
    // Its place in the block can't be changed by hand.
    assert_eq!(cmd::new_cel(e.scene(), &layer, 13).unwrap_err(), Refused::Timed);
    assert_eq!(cmd::remove_cel(e.scene(), &layer, 13).unwrap_err(), Refused::Timed);
}

#[test]
fn lists_get_keyframes_like_numbers_do() {
    let mut e = editor();
    let (layer, node) = effect(&mut e);
    let list = |n: &[f32]| std::sync::Arc::<[f32]>::from(n);
    let change = |n: &[f32]| cmd::NodeChange { lists: vec![("warp".into(), list(n))], ..Default::default() };
    act(&mut e, |s| cmd::change_node(s, &node, &change(&[1.0, 2.0]), 0));
    assert!(e.scene().nodes[&node].keys.is_empty());
    act(&mut e, |s| cmd::add_list_key(s, &node, "warp", &list(&[1.0, 2.0]), 0));
    act(&mut e, |s| cmd::change_node(s, &node, &change(&[5.0, 0.0]), 8));
    act(&mut e, |s| cmd::set_ease(s, &[(node.clone(), 0)], Some("warp"), Ease::Sharp));
    let at = |e: &Editor, t: f32| list_at(&e.scene().effect_at(&layer, 0).unwrap().node.keys["warp"], t, None).unwrap().to_vec();
    assert_eq!(at(&e, 4.0), [3.0, 1.0]);
    act(&mut e, |s| cmd::set_ease(s, &[(node.clone(), 0)], None, Ease::Hold));
    assert_eq!(at(&e, 7.0), [1.0, 2.0]);
    // They move, and the last one leaves its value behind.
    act(&mut e, |s| cmd::move_keys(s, &[(node.clone(), 8)], -2, false));
    act(&mut e, |s| cmd::remove_keys(s, &[(node.clone(), 0), (node.clone(), 6)], None));
    let left = &e.scene().nodes[&node];
    assert!(left.keys.is_empty());
    assert_eq!(*read_list(&left.params.iter().find(|p| p.0 == "warp").unwrap().1).unwrap(), [5.0, 0.0]);
}
