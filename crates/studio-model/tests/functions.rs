use studio_model::commands as cmd;
use studio_model::order::inputs;
use studio_model::*;

fn run<T>(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<(Transaction, T), cmd::Refused>) -> T {
    let (t, value) = f(e.scene()).unwrap();
    e.apply(t).unwrap();
    value
}
fn act(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<Transaction, cmd::Refused>) {
    run(e, |s| Ok((f(s)?, ())));
}

/// The inputs of a composite by name, from the front to the back.
fn order(e: &Editor, composite: &Id) -> String {
    let s = e.scene();
    let name = |id: &Id| s.groups.get(id).map(|g| g.name.clone()).or(s.nodes.get(id).map(|n| n.name.clone().unwrap_or(n.kind.trim_start_matches("core.").into()))).unwrap();
    inputs(s)[composite].iter().map(|id| name(id)).collect::<Vec<_>>().join(" ")
}
fn rows(e: &Editor) -> String {
    let s = e.scene();
    s.groups[&Id::root()].rows.iter().map(|r| s.layers.get(r).map_or_else(|| s.groups[r].name.clone(), |l| l.name.clone())).collect::<Vec<_>>().join(" ")
}

#[test]
fn moving_an_input_of_a_composite_moves_its_layer() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let root = Id::root();
    let [c, b, a] = ["c", "b", "a"].map(|n| run(&mut e, |s| cmd::add_drawing_layer(s, &root, n, 0)));
    let mix = cmd::composite(e.scene(), &root).unwrap();
    let shown = |e: &Editor, layer: &Id| e.scene().placed_on(layer)[0].clone();
    assert_eq!(order(&e, &mix), "a-1 b-1 c-1");
    let [ia, ib, ic] = [&a, &b, &c].map(|l| shown(&e, l));
    act(&mut e, |s| cmd::reorder_input(s, &mix, &ic, Some(&ia)));
    assert_eq!((order(&e, &mix), rows(&e)), ("c-1 a-1 b-1".into(), "c a b".into()));
    act(&mut e, |s| cmd::reorder_input(s, &mix, &ic, None));
    assert_eq!((order(&e, &mix), rows(&e)), ("a-1 b-1 c-1".into(), "a b c".into()));
    // Where it already is, nothing changes.
    assert!(cmd::reorder_input(e.scene(), &mix, &ia, Some(&ib)).unwrap().edits.is_empty());

    // An effect goes where its input is, so moving it moves that layer.
    let fade = run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new("core.opacity"), [0.0; 2]));
    act(&mut e, |s| Ok(cmd::connect(s, &b, &fade, "image")));
    assert_eq!(order(&e, &mix), "a-1 opacity c-1");
    act(&mut e, |s| cmd::reorder_input(s, &mix, &fade, Some(&ia)));
    assert_eq!((order(&e, &mix), rows(&e)), ("opacity a-1 c-1".into(), "b a c".into()));

    // Two drawings on one layer go together.
    run(&mut e, |s| cmd::add_drawing(s, &a, 5));
    assert_eq!(order(&e, &mix), "opacity a-2 a-1 c-1");
    act(&mut e, |s| cmd::reorder_input(s, &mix, &ic, Some(&shown(&Editor::new(s.clone()), &a))));
    assert_eq!((order(&e, &mix), rows(&e)), ("opacity c-1 a-2 a-1".into(), "b c a".into()));
    assert!(e.problems().is_empty() && e.scene().nodes[&mix].params.is_empty());
}

#[test]
fn a_composite_can_have_an_order_that_the_timeline_cannot_say() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let root = Id::root();
    let [c, a] = ["c", "a"].map(|n| run(&mut e, |s| cmd::add_drawing_layer(s, &root, n, 0)));
    let mix = cmd::composite(e.scene(), &root).unwrap();
    // Both effects show the same layer, so moving its row can't tell them apart.
    let [glow, tint] = ["core.glow", "core.tint"].map(|k| run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new(k), [0.0; 2])));
    for effect in [&glow, &tint] {
        act(&mut e, |s| Ok(cmd::connect(s, &a, effect, "image")));
        act(&mut e, |s| Ok(cmd::connect(s, effect, &mix, "image")));
    }
    let ic = e.scene().placed_on(&c)[0].clone();
    let before = order(&e, &mix);
    let (first, second) = if before.starts_with("glow") { (&glow, &tint) } else { (&tint, &glow) };
    act(&mut e, |s| cmd::reorder_input(s, &mix, second, Some(first)));
    assert_ne!(order(&e, &mix), before);
    // c between them, which no row could do.
    act(&mut e, |s| cmd::reorder_input(s, &mix, &ic, Some(first)));
    let names: Vec<String> = order(&e, &mix).split(' ').map(String::from).collect();
    assert_eq!((names.len(), names[1].as_str()), (3, "c-1"));
    // Something new is where the timeline has it.
    run(&mut e, |s| cmd::add_drawing_layer(s, &root, "front", 0));
    assert!(order(&e, &mix).starts_with("front-1 "));
    // Moving a row on the timeline counts for that row again.
    act(&mut e, |s| cmd::move_row(s, &c, &cmd::Place::Below(a.clone())));
    assert!(order(&e, &mix).ends_with(" c-1"), "{}", order(&e, &mix));
    assert!(e.problems().is_empty());

    // In a drawing, the parts themselves have an order.
    let drawing = e.scene().placed_on(&a)[0].clone();
    let inner = cmd::composite(e.scene(), &drawing).unwrap();
    assert_eq!(order(&e, &inner), "stroke sketch fill");
    let [stroke, fill] = [0, 2].map(|i| e.scene().groups[&drawing].nodes[i].clone());
    act(&mut e, |s| cmd::reorder_input(s, &inner, &fill, Some(&stroke)));
    assert_eq!(order(&e, &inner), "fill stroke sketch");
}

#[test]
fn keys_get_handles_formulas_and_other_places_one_setting_at_a_time() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let move_it = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new("core.transform"), [0.0; 2]));
    for (frame, x) in [(0, 0.0), (10, 50.0), (20, 60.0)] {
        act(&mut e, |s| cmd::add_keys(s, &move_it, &[("x", x), ("y", x)], frame));
    }
    let point = |name: &str, frame: i32| (move_it.clone(), name.to_string(), frame);
    let at = |e: &Editor, name: &str, f: f32| e.scene().nodes[&move_it].animated(name, When::plain(f)).unwrap();
    let keys = |e: &Editor, name: &str| e.scene().nodes[&move_it].keys[name].clone();
    let y = (0..=20).map(|f| at(&e, "y", f as f32)).collect::<Vec<_>>();

    // Dragging a handle turns the other one along. Both sides become curves.
    act(&mut e, |s| cmd::set_handle(s, &point("x", 10), Side::Left, [-4.0, -8.0], false));
    let x = keys(&e, "x");
    assert_eq!(x.iter().map(|k| k.ease).collect::<Vec<_>>(), [Ease::Curve, Ease::Curve, Ease::Smooth]);
    let [rx, ry] = x[1].handles[1];
    assert!((ry / rx - 2.0).abs() < 1e-4 && rx > 0.0, "{:?}", x[1]);
    act(&mut e, |s| cmd::set_handle(s, &point("x", 10), Side::Right, [3.0, 0.0], true));
    assert_eq!((keys(&e, "x")[1].corner, keys(&e, "x")[1].handles), (true, [[-4.0, -8.0], [3.0, 0.0]]));
    act(&mut e, |s| cmd::set_corner(s, &[point("x", 10)], false));
    assert_eq!(keys(&e, "x")[1].handles, [[-4.0, -4.0], [3.0, 3.0]]);
    // A new key on the curve doesn't change it.
    let before: Vec<f32> = (0..=20).map(|f| at(&e, "x", f as f32)).collect();
    let six = before[6];
    act(&mut e, |s| cmd::add_keys(s, &move_it, &[("x", six)], 6));
    for f in 0..=20 {
        assert!((at(&e, "x", f as f32) - before[f]).abs() < 0.01, "frame {f}");
    }

    // Keys move and are deleted for one setting only.
    act(&mut e, |s| cmd::move_points(s, &[point("x", 6), point("x", 10)], 4, 5.0));
    assert_eq!(keys(&e, "x").iter().map(|k| k.frame).collect::<Vec<_>>(), [0, 10, 14, 20]);
    assert_eq!(keys(&e, "x")[2].value, 55.0);
    act(&mut e, |s| cmd::remove_points(s, &[point("x", 0), point("x", 10)]));
    act(&mut e, |s| cmd::set_point(s, &point("x", 14), 1.0));
    assert_eq!((keys(&e, "x").len(), at(&e, "x", 14.0)), (2, 1.0));

    // A formula, which a tool can't overrule.
    act(&mut e, |s| cmd::set_expression(s, &point("x", 14), 0.0, "value + t"));
    assert_eq!((at(&e, "x", 16.0), at(&e, "x", 20.0)), (17.0, 60.0));
    assert_eq!(cmd::set_values(e.scene(), &move_it, &[("x", 3.0)], Some(16)), Err(cmd::Refused::Expression));
    act(&mut e, |s| cmd::set_values(s, &move_it, &[("x", 3.0)], Some(20)));
    act(&mut e, |s| cmd::set_point_ease(s, &[point("x", 14)], Ease::Hold));
    assert_eq!((at(&e, "x", 16.0), keys(&e, "x")[0].expression.clone()), (1.0, None));
    // Without any keys yet, it starts the animation.
    act(&mut e, |s| cmd::set_expression(s, &point("rotation", 0), 7.0, "value + wave(24, 10)"));
    assert_eq!((at(&e, "rotation", 0.0), at(&e, "rotation", 6.0)), (7.0, 17.0));
    assert_eq!((0..=20).map(|f| at(&e, "y", f as f32)).collect::<Vec<_>>(), y);
    assert!(e.problems().is_empty());

    // All of it is there again after saving, and the frame of a block counts.
    let dir = std::env::temp_dir().join(format!("studio-functions-{}", Id::new("t")));
    store::save_scene(&dir, e.scene(), None).unwrap();
    let loaded = store::load_scene(&dir, &e.scene().info.id).unwrap();
    assert_eq!((&loaded.value, loaded.problems.len()), (e.scene(), 0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn drawings_are_shown_again_copied_and_renamed_and_notes_are_kept() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "a", 4));
    let block = e.scene().layers[&layer].blocks[0].clone();
    act(&mut e, |s| cmd::resize_block(s, &block, 20));
    let first = e.scene().cel_at(&layer, 4).unwrap().clone();
    let peg = Peg { name: "hand".into(), at: [1.0, 2.0], extra: vec![] };
    act(&mut e, |s| cmd::edit_art(s, &first, "", |a| a.pegs.push(peg)));
    let copy = run(&mut e, |s| cmd::duplicate_cel(s, &layer, 8));
    let shown = |e: &Editor| (4..24).map(|f| if e.scene().cel_at(&layer, f) == Some(&first) { '1' } else { '2' }).collect::<String>();
    assert_eq!(shown(&e), "11112222222222222222");
    assert_eq!((e.scene().cels[&copy].art.clone(), &*e.scene().cels[&copy].name), (e.scene().cels[&first].art.clone(), "a-1-2"));
    act(&mut e, |s| cmd::expose_cel(s, &layer, 12, &first));
    act(&mut e, |s| cmd::expose_cel(s, &layer, 14, &copy));
    assert_eq!(shown(&e), "11112222112222222222");
    // Where it shows already, nothing changes.
    assert!(cmd::expose_cel(e.scene(), &layer, 13, &first).unwrap().edits.is_empty());
    assert_eq!(cmd::rename_cel(e.scene(), &copy, "a-1-1"), Err(cmd::Refused::BadName));
    act(&mut e, |s| cmd::rename_cel(s, &copy, " blink "));
    assert_eq!(e.scene().cels[&copy].name, "blink");
    assert_eq!(cmd::expose_cel(e.scene(), &layer, 40, &first), Err(cmd::Refused::NoBlock));
    assert!(e.problems().is_empty());

    let note = |frame, text: &str, done| Note { frame, text: text.into(), done };
    act(&mut e, |s| Ok(cmd::set_notes(s, vec![note(9, "Slower", false), note(2, "Eyes", true)])));
    assert_eq!(e.scene().info.notes(), [note(2, "Eyes", true), note(9, "Slower", false)]);
    assert_eq!(e.history().0.last(), Some(&"Change notes"));
    e.undo();
    assert_eq!((e.scene().info.notes().len(), e.history().1), (0, vec!["Change notes"]));
}
