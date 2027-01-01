use std::sync::Arc;
use studio_model::json::Value;
use studio_model::{Catalog, Ease, Editor, Id, Key, Node, NodeInfo, Preset, Scene, Step, Transaction, Upgrade, ValueType, commands as cmd, upgrade};

/// Version 2 of a node without version 1. Its size is in percent now, its input and
/// output have other names, and one setting is gone.
fn catalog() -> Catalog {
    let steps = vec![
        Step::Scale { name: "size".into(), by: 100.0, plus: 1.0 },
        Step::Rename { from: "size".into(), to: "width".into() },
        Step::Rename { from: "in".into(), to: "from".into() },
        Step::Rename { from: "out".into(), to: "to".into() },
        Step::Remove { name: "old".into() },
        Step::Default { name: "soft".into(), value: Value::Bool(true) },
    ];
    let mut all = Catalog::default();
    let info = NodeInfo { inputs: vec![("from".into(), ValueType::Number)], outputs: vec![("to".into(), ValueType::Number)], upgrades: vec![Upgrade { from: 1, steps }], ..Default::default() };
    all.add("acme.a", 2, info);
    all
}

#[test]
fn settings_keyframes_and_wires_go_along() {
    let mut e = Editor::new(Scene::new("Test", 10));
    let mut node = Node { params: vec![("size".into(), Value::float(0.5)), ("old".into(), Value::float(3.0)), ("mine".into(), Value::float(4.0))], ..Node::new("acme.a") };
    node.keys.insert("size".into(), vec![Key { handles: [[-1.0, 0.1], [1.0, 0.2]], ..Key::number(0, 0.5, Ease::Curve) }]);
    let mut ids = vec![];
    for _ in 0..2 {
        let (t, id) = cmd::add_graph_node(e.scene(), &Id::root(), node.clone(), [0.0; 2]).unwrap();
        e.apply(t).unwrap();
        ids.push(id);
    }
    // Both ends of this wire have new names.
    let wire = studio_model::Wire { from: ids[0].clone(), to: ids[1].clone(), output: "out".into(), socket: "in".into(), automatic: false, extra: vec![] };
    e.apply(Transaction::new("Wire", vec![studio_model::Edit::Wire(Id::new("w"), Some(Arc::new(wire)))])).unwrap();
    // Without knowing the type, nothing happens.
    assert!(upgrade(e.scene()).is_none());

    let before = e.scene().clone();
    let new = before.clone().with_catalog(Arc::new(catalog()));
    let node = &new.nodes[&ids[0]];
    let params = |n: &Node| n.params.iter().map(|(k, v)| (k.clone(), v.as_float().unwrap_or(-1.0))).collect::<Vec<_>>();
    assert_eq!((node.kind_version, params(node)), (2, vec![("width".into(), 51.0), ("mine".into(), 4.0), ("soft".into(), -1.0)]));
    let key = &node.keys["width"][0];
    assert_eq!((key.value, key.handles, node.keys.len()), (51.0, [[-1.0, 10.0], [1.0, 20.0]], 1));
    let wire = new.wires.values().find(|w| w.from == ids[0]).unwrap();
    assert_eq!((&*wire.output, &*wire.socket), ("to", "from"));
    assert!(upgrade(&new).is_none());

    // While the old version is there, nothing changes.
    let mut both = catalog();
    both.add("acme.a", 1, NodeInfo::default());
    assert!(upgrade(&before.clone().with_catalog(Arc::new(both))).is_none());
}

#[test]
fn presets_of_the_project_are_updated_when_they_are_used() {
    let mut preset = Preset::drawing();
    let node = Id::parse("p-extra").unwrap();
    preset.nodes.insert(node.clone(), Node { params: vec![("size".into(), Value::float(0.5))], ..Node::new("acme.a") });
    preset.groups.get_mut(&preset.root.clone()).unwrap().nodes.push(node);
    let mut scene = Scene::new("Test", 10).with_catalog(Arc::new(catalog()));
    scene.presets = Arc::new([(Preset::drawing_id(), Arc::new(preset))].into());
    let (t, _) = cmd::add_preset(&scene, &Id::root(), &Preset::drawing_id(), "legs", 0).unwrap();
    let mut e = Editor::new(scene);
    e.apply(t).unwrap();
    let node = e.scene().nodes.values().find(|n| n.kind == "acme.a").unwrap();
    assert_eq!((node.kind_version, &*node.params[0].0), (2, "width"));
}
