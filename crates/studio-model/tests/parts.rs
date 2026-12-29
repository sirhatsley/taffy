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
    act(&mut e, |s| cmd::add_part_to_layer(s, &layer, &Node::new("core.sketch")));
    // Drawings that come later get one too.
    run(&mut e, |s| cmd::cel_for_stroke(s, &layer, 9, true));
    let s = e.scene();
    assert_eq!(s.layers[&layer].blocks.len(), 3);
    for block in &s.layers[&layer].blocks {
        let group = &s.groups[&s.blocks[block].places];
        let kinds: Vec<_> = group.nodes.iter().map(|n| s.nodes[n].kind.as_str()).collect();
        assert_eq!(kinds, ["core.stroke", "core.sketch", "core.fill", "core.composite"]);
        let [stroke, sketch] = [0, 1].map(|i| &group.nodes[i]);
        assert_eq!(s.nodes[stroke].drawing, s.nodes[sketch].drawing);
        let from: Vec<_> = s.wires.values().filter(|w| w.to == *sketch).map(|w| (&w.from, &*w.output, &*w.socket)).collect();
        assert_eq!(from, [(stroke, "strokes", "strokes")]);
        assert!(s.wires.values().any(|w| w.from == *sketch && w.to == group.nodes[3] && w.is_image()));
    }
    assert!(e.problems().is_empty());
    // Doing it again changes nothing.
    let before = e.scene().nodes.len();
    act(&mut e, |s| cmd::add_part_to_layer(s, &layer, &Node::new("core.sketch")));
    assert_eq!(e.scene().nodes.len(), before);
    act(&mut e, |s| cmd::remove_part_from_layer(s, &layer, "core.sketch"));
    assert!(e.problems().is_empty() && e.scene().layers[&layer].parts.is_empty());
    assert!(e.scene().nodes.values().all(|n| n.kind != "core.sketch"));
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
    act(&mut e, |s| cmd::add_part_to_layer(s, &layer, &Node::new("core.sketch")));
    let cel = e.scene().cel_at(&layer, 0).unwrap().clone();
    let point = StrokePoint { path: PathPoint::default(), width: 0.5 };
    let color = Color::Fixed { space: "linear-srgb".into(), rgba: [0.0; 4] };
    let stroke = Stroke { id: Id::new("s"), color, points: vec![point], pencil: Some(4.0), extra: vec![] };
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
