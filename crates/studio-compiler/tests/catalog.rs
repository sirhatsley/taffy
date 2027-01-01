//! Commands treat a plugin like a node that comes with the program, since they go
//! by what each type says about itself.

use std::collections::BTreeMap;
use std::sync::Arc;
use studio_compiler::*;
use studio_model::commands::{self as cmd, Refused};
use studio_model::*;

/// A node for drawings, that follows the timing of a Brush.
struct Part {
    id: &'static str,
    role: Role,
    inputs: &'static [Socket],
    outputs: &'static [Socket],
}
impl NodeType for Part {
    fn describe(&self) -> Description {
        Description {
            in_drawing: true,
            inputs: self.inputs.into(),
            outputs: self.outputs.into(),
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(0.0); }".into(),
            ..Description::new(self.id, self.role)
        }
    }
}
const TIMED: &[Socket] = &[Socket::new(TIMING, "Timing", ValueType::Timing)];
const PEGS: &[Socket] = &[Socket::new(cmd::PEGS, "Pegs", ValueType::Pegs)];

fn setup() -> (Editor, Compiler, Id) {
    let mut registry = Registry::builtin();
    for part in [
        Part { id: "acme.wash", role: Role::Source, inputs: TIMED, outputs: &[] },
        Part { id: "acme.nib", role: Role::Source, inputs: TIMED, outputs: TIMED },
        Part { id: "acme.pins", role: Role::Value, inputs: TIMED, outputs: PEGS },
        Part { id: "acme.stamp", role: Role::Source, inputs: &[], outputs: &[] },
    ] {
        registry.add(Box::new(part)).unwrap();
    }
    let mut e = Editor::new(Scene::new("Shot", 48));
    e.set_catalog(Arc::new(registry.catalog()));
    let (t, layer) = cmd::add_drawing_layer(e.scene(), &Id::root(), "a", 0).unwrap();
    e.apply(t).unwrap();
    let group = e.scene().placed_on(&layer)[0].clone();
    (e, Compiler::new(registry), group)
}
fn run(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<(Transaction, Id), Refused>) -> Id {
    let (t, id) = f(e.scene()).unwrap();
    e.apply(t).unwrap();
    id
}
/// The wires of a node, as `output>input`, without the ends.
fn wires(e: &Editor, node: &Id) -> Vec<String> {
    let mut all: Vec<String> = e.scene().wires.values().filter(|w| w.to == *node || w.from == *node).map(|w| format!("{}>{}", w.output, w.socket)).collect();
    all.sort();
    all
}

#[test]
fn plugins_in_a_drawing_are_wired_by_what_they_say() {
    let (mut e, mut c, group) = setup();
    for (kind, expected) in [
        ("acme.wash", vec!["image>image", "timing>timing"]),
        // Without a picture, it isn't sent to the composite, but its pegs are.
        ("acme.pins", vec!["pegs>pegs", "timing>timing"]),
        // It asks for nothing.
        ("acme.stamp", vec!["image>image"]),
        ("core.drawOn", vec!["image>image", "strokes>strokes"]),
    ] {
        let node = run(&mut e, |s| cmd::add_part(s, &group, Node::new(kind)));
        assert_eq!(wires(&e, &node), expected, "{kind}");
    }
    assert!(c.compile(e.scene(), &BTreeMap::new(), 0).problems.is_empty() && e.problems().is_empty());
}

#[test]
fn a_plugin_can_be_the_brush_of_a_drawing() {
    let (mut e, _, _) = setup();
    let (t, [layer, nib]) = cmd::add_drawn_node(e.scene(), &Id::root(), "ink", 0, Node::new("acme.nib")).unwrap();
    e.apply(t).unwrap();
    let fill = run(&mut e, |s| cmd::add_follower(s, &layer, Node::new(cmd::FILL)));
    assert_eq!(e.scene().follows(&fill, 0).map(|f| f.0), Some(&layer));
    assert!(e.scene().wires.values().any(|w| w.from == nib && w.to == fill && w.output == TIMING));
}

#[test]
fn only_what_fits_can_be_connected() {
    let (mut e, mut c, group) = setup();
    let mut add = |kind: &str| run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new(kind), None));
    let [color, number, turn, get, mix] = ["core.color", "core.number", "core.transform", "core.getPeg", "core.mixColors"].map(&mut add);
    let missing = add("gone.node");
    let connect = |from: &Id, output: &str, to: &Id, socket: &str| cmd::connect_value(e.scene(), from, output, to, socket).map(|_| ());
    assert_eq!(connect(&number, "number", &turn, "x"), Ok(()));
    assert_eq!(connect(&color, "value", &mix, "first"), Ok(()));
    assert_eq!(connect(&color, "value", &turn, "x"), Err(Refused::WrongType { gives: ValueType::Color, takes: ValueType::Number }));
    assert_eq!(connect(&color, "value", &turn, "nonsense"), Err(Refused::NotHere));
    assert_eq!(connect(&number, "nonsense", &turn, "x"), Err(Refused::NotHere));
    assert_eq!(connect(&group, cmd::PEGS, &get, "peg"), Ok(()));
    assert_eq!(connect(&group, "image", &get, "from"), Ok(()));
    // Nobody knows what it has.
    let gone = Err(Refused::NotInstalled("gone.node".into()));
    assert_eq!((connect(&missing, "x", &turn, "x"), connect(&number, "number", &missing, "x")), (gone.clone(), gone));

    // A wire that is there already stays, and so do edits of other things.
    let mut scene = e.scene().clone();
    let old = Wire { from: missing.clone(), to: turn.clone(), output: "x".into(), socket: "x".into(), automatic: false, extra: vec![] };
    Arc::make_mut(&mut scene.wires).insert(Id::new("w"), Arc::new(old));
    let mut e = Editor::new(scene);
    e.apply(cmd::connect_value(e.scene(), &number, "number", &turn, "y").unwrap()).unwrap();
    assert_eq!(wires(&e, &missing), ["x>x"]);
    c.compile(e.scene(), &BTreeMap::new(), 0);
}

#[test]
fn only_the_nodes_on_a_layer_that_have_an_input_get_a_wire() {
    let (mut e, _, _) = setup();
    let layer = run(&mut e, |s| cmd::add_layer(s, &Id::root(), "effects"));
    run(&mut e, |s| cmd::add_node(s, &layer, Node::new("core.opacity"), 0, 5));
    run(&mut e, |s| cmd::add_node(s, &layer, Node::new("core.transform"), 5, 5));
    let number = run(&mut e, |s| cmd::add_graph_node(s, &Id::root(), Node::new("core.number"), None));
    e.apply(cmd::connect_value(e.scene(), &number, "number", &layer, "rotation").unwrap()).unwrap();
    let to: Vec<&str> = e.scene().wires.values().filter(|w| w.from == number).map(|w| &*e.scene().nodes[&w.to].kind).collect();
    assert_eq!(to, ["core.transform"]);
}

#[test]
fn every_node_says_what_it_does() {
    for kind in Registry::builtin().types() {
        assert!(!kind.about().is_empty() && kind.group() != "Other", "{}", kind.id());
    }
}

#[test]
fn a_condition_goes_by_the_default_until_something_is_chosen() {
    let registry = Registry::builtin();
    let brush = registry.newest(cmd::STROKE).unwrap();
    let tool = brush.tools().iter().find(|t| !t.more.is_empty()).unwrap();
    let section = |label: &str| tool.more.iter().find(|s| s.label == label).unwrap();
    let matters = |tip: Option<&str>| {
        let values = tip.map(|t| ("tip".to_string(), studio_model::json::Value::text(t))).into_iter().collect();
        ["Pen", "Stamps", "Bristles"].map(|s| tool.matters(section(s), &values))
    };
    assert_eq!(matters(None), [true, false, true]);
    assert_eq!(matters(Some("Leaf")), [true, true, false]);
}
