use std::sync::Arc;
use studio_model::commands as cmd;
use studio_model::*;

fn run<T>(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<(Transaction, T), cmd::Refused>) -> T {
    let (t, value) = f(e.scene()).unwrap();
    e.apply(t).unwrap();
    value
}
fn kinds(s: &Scene, layer: &Id, block: usize) -> Vec<String> {
    let group = &s.groups[&s.blocks[&s.layers[layer].blocks[block]].places];
    group.nodes.iter().map(|n| s.nodes[n].kind.clone()).collect()
}

#[test]
fn a_changed_drawing_can_be_kept_as_a_preset() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let layer = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "rough", 0));
    assert_eq!(kinds(e.scene(), &layer, 0), ["core.stroke", "core.sketch", "core.fill", "core.drawingPeg", "core.composite"]);
    let group = e.scene().blocks[&e.scene().layers[&layer].blocks[0]].places.clone();
    let boil = run(&mut e, |s| cmd::add_graph_node(s, &group, Node::new("core.boil"), [5.0, 6.0]));
    let [stroke, mix] = [0, 4].map(|i| e.scene().groups[&group].nodes[i].clone());
    e.apply(cmd::insert(e.scene(), &boil, &stroke, &mix).unwrap()).unwrap();

    let preset = Preset::of(e.scene(), &layer, 0, "Rough").unwrap();
    assert!(preset.is_drawing() && Preset::drawing().is_drawing());
    let preset = Preset::read(preset.write()).unwrap();
    let id = Id::new("preset");
    let with = |e: &Editor, id: &Id| Scene { presets: Arc::new([(id.clone(), Arc::new(preset.clone()))].into()), ..e.scene().clone() };
    let mut e = Editor::new(with(&e, &id));
    let new = run(&mut e, |s| cmd::add_preset(s, &Id::root(), &id, "layer 2", 3));
    // Every new drawing on the layer is made the same way, with its own art.
    run(&mut e, |s| cmd::cel_for_stroke(s, &new, 9, true));
    let s = e.scene();
    for block in 0..2 {
        assert_eq!(kinds(s, &new, block), ["core.stroke", "core.sketch", "core.fill", "core.drawingPeg", "core.composite", "core.boil"]);
        let group = &s.groups[&s.blocks[&s.layers[&new].blocks[block]].places];
        let into = |to: &Id| s.wires.values().filter(|w| w.to == *to && w.is_image()).map(|w| s.nodes[&w.from].kind.as_str()).collect::<Vec<_>>();
        assert_eq!((into(&group.nodes[5]), into(&group.nodes[4]).len()), (vec!["core.stroke"], 3));
    }
    assert_eq!(s.drawings.len(), 3);
    assert!(e.problems().is_empty());
    // Other layers still get the usual drawing, until that is replaced.
    let plain = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "c", 0));
    assert_eq!(kinds(e.scene(), &plain, 0).len(), 5);
    let mut e = Editor::new(with(&e, &Preset::drawing_id()));
    let plain = run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), "d", 0));
    assert_eq!(kinds(e.scene(), &plain, 0).len(), 6);
}

#[test]
fn a_group_with_layers_can_be_a_preset_and_pegs_stay_inside_it() {
    let mut e = Editor::new(Scene::new("Shot", 48));
    let root = Id::root();
    let arm = run(&mut e, |s| cmd::add_drawing_layer(s, &root, "arm", 0));
    let sword = run(&mut e, |s| cmd::add_drawing_layer(s, &root, "sword", 0));
    let follow = run(&mut e, |s| cmd::follow_peg(s, &sword, Node::new(cmd::FOLLOW_PEG), "peg", cmd::peg_reference(&arm, "hand")));
    let lean = run(&mut e, |s| cmd::add_layer(s, &root, "lean"));
    run(&mut e, |s| cmd::add_effect(s, &lean, Node::new("core.transform"), 0));
    let group = run(&mut e, |s| cmd::group_items(s, &[arm.clone(), sword, follow, lean], "Fighter"));
    let preset = Preset::of(e.scene(), &group, 0, "Fighter").unwrap();
    assert!(!preset.is_drawing());

    let dir = std::env::temp_dir().join(format!("studio-presets-{}", Id::new("t")));
    let id = Id::new("preset");
    store::save_preset(&dir, &id, &preset).unwrap();
    std::fs::write(dir.join("presets/broken-1.json"), "{").unwrap();
    let loaded = store::load_presets(&dir);
    assert_eq!((loaded.problems.len(), &*loaded.value[&id]), (1, &preset));
    let mut e = Editor::new(Scene { presets: Arc::new(loaded.value), ..e.scene().clone() });
    let copy = run(&mut e, |s| cmd::add_preset(s, &root, &id, "Fighter 2", 7));
    let s = e.scene();
    assert_eq!((s.groups[&copy].name.as_str(), s.groups[&copy].rows.len(), s.groups[&copy].nodes.len()), ("Fighter 2", 3, 2));
    let inside = |id: &Id| s.groups[&copy].rows.contains(id);
    let uses = s.groups[&copy].nodes.iter().flat_map(|n| &s.nodes[n].params).find_map(|(_, v)| cmd::read_peg_reference(v)).unwrap();
    assert!(inside(&uses.0) && uses.0 != arm && s.layers[&uses.0].name == "arm");
    // Drawings start on this frame, and effects are always there.
    let starts: Vec<_> = s.groups[&copy].rows.iter().map(|r| { let b = &s.blocks[&s.layers[r].blocks[0]]; (b.start, b.visible_length) }).collect();
    assert_eq!(starts, [(0, 48), (7, 1), (7, 1)]);
    assert!(e.problems().is_empty());
    store::remove_preset(&dir, &id).unwrap();
    assert!(store::load_presets(&dir).value.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}
