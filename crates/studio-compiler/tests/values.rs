//! Values in the graph: pegs, numbers and colors, and the tools of drawings.

use std::collections::BTreeMap;
use std::sync::Arc;
use studio_compiler::*;
use studio_model::commands as cmd;
use studio_model::json::{Object, Value};
use studio_model::*;

struct Test {
    e: Editor,
    c: Compiler,
}

impl Test {
    fn new() -> Test {
        Test { e: Editor::new(Scene::new("Shot", 48)), c: Compiler::new(Registry::builtin()) }
    }
    fn run<T>(&mut self, f: impl FnOnce(&Scene) -> Result<(Transaction, T), cmd::Refused>) -> T {
        let (t, value) = f(self.e.scene()).unwrap();
        self.e.apply(t).unwrap();
        value
    }
    fn act(&mut self, f: impl FnOnce(&Scene) -> Result<Transaction, cmd::Refused>) {
        self.run(|s| Ok((f(s)?, ())));
    }
    /// A layer with one drawing on each of some frames, held until the next. Each
    /// has pegs with a name and a position.
    fn drawings(&mut self, name: &str, all: &[(i32, &[(&str, [f32; 2])])]) -> Id {
        let layer = self.run(|s| cmd::add_drawing_layer(s, &Id::root(), name, 0));
        let group = self.e.scene().placed_on(&layer)[0].clone();
        self.run(|s| cmd::add_part(s, &group, Node::new(cmd::DRAWING_PEG)));
        let block = self.e.scene().layers[&layer].blocks[0].clone();
        self.act(|s| cmd::resize_block(s, &block, 40));
        for (frame, pegs) in all {
            let cel = self.run(|s| cmd::cel_for_stroke(s, &layer, *frame, true));
            let pegs = pegs.iter().map(|(name, at)| Peg { name: name.to_string(), at: *at, extra: vec![] }).collect();
            self.act(|s| cmd::edit_art(s, &cel, "Pegs", |art| art.pegs = pegs));
        }
        layer
    }
    /// A node in the graph with some settings.
    fn node(&mut self, kind: &str, params: &[(&str, Value)]) -> Id {
        let mut node = Node::new(kind);
        node.params = params.iter().map(|(name, v)| (name.to_string(), v.clone())).collect();
        self.run(|s| cmd::add_graph_node(s, &Id::root(), node, [0.0; 2]))
    }
    fn wire(&mut self, from: &Id, output: &str, to: &Id, socket: &str) {
        self.act(|s| cmd::connect_value(s, from, output, to, socket));
    }
    fn output(&self, node: &Id, name: &str, frame: i32) -> Option<Data> {
        let scene = self.e.scene();
        self.c.output(&Use::new(scene), &scene.effect_at(node, frame).unwrap(), name)
    }
    fn number(&self, node: &Id, name: &str, frame: i32) -> f32 {
        match self.output(node, name, frame) {
            Some(Data::Number(n)) => n,
            other => panic!("{other:?}"),
        }
    }
    /// Where a point on a layer's drawing shows.
    fn shows(&self, layer: &Id, at: [f32; 2], frame: i32) -> [f32; 2] {
        let route = self.c.route(self.e.scene(), layer, frame).unwrap();
        self.c.to_picture(&route, at).unwrap()
    }
    fn problems(&mut self, frame: i32) -> Vec<String> {
        self.c.compile(self.e.scene(), &BTreeMap::new(), frame).problems.iter().map(|p| p.message.clone()).collect()
    }
}

fn float(n: f32) -> Value {
    Value::float(n)
}
fn near(a: [f32; 2], b: [f32; 2]) {
    assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 0.01, "{a:?} should be {b:?}");
}

#[test]
fn numbers_go_through_the_graph_into_settings() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[]);
    let move_it = t.node("core.transform", &[("x", float(5.0))]);
    t.act(|s| Ok(cmd::connect(s, &layer, &move_it, "image")));
    near(t.shows(&layer, [0.0; 2], 3), [5.0, 0.0]);
    // Twice the number of the frame, through a point and back.
    let time = t.node("core.time", &[]);
    let double = t.node("core.math", &[("does", Value::text("Multiply")), ("b", float(2.0))]);
    let point = t.node("core.point", &[("y", float(7.0))]);
    let split = t.node("core.splitPoint", &[]);
    t.wire(&time, "frame", &double, "a");
    t.wire(&double, "result", &point, "x");
    t.wire(&point, "point", &split, "point");
    t.wire(&split, "x", &move_it, "x");
    t.wire(&split, "y", &move_it, "y");
    near(t.shows(&layer, [0.0; 2], 3), [8.0, 7.0]);
    assert_eq!(t.problems(3), [""; 0]);
    // The picture still goes where it went, and values never reach it.
    assert_eq!(t.c.compile(t.e.scene(), &BTreeMap::new(), 3).layers.len(), 1);
    // A loop is refused.
    assert_eq!(cmd::connect_value(t.e.scene(), &split, "x", &double, "b").unwrap_err(), cmd::Refused::Loop);
    // Without the wire, the setting's own value counts again.
    let wire = t.e.scene().wires.iter().find(|(_, w)| w.socket == "y").unwrap().0.clone();
    t.act(|s| cmd::disconnect(s, &wire));
    near(t.shows(&layer, [0.0; 2], 3), [8.0, 0.0]);
    // Wires of the wrong type do nothing, and are reported.
    let mut scene = t.e.scene().clone();
    let bad = Wire { from: point, to: move_it, output: "point".into(), socket: "rotation".into(), automatic: false, extra: vec![] };
    Arc::make_mut(&mut scene.wires).insert(Id::new("w"), bad.into());
    let frame = t.c.compile(&scene, &BTreeMap::new(), 3);
    assert!(frame.problems.iter().any(|p| p.message.contains("can't be connected")), "{:?}", frame.problems);
    // Dividing by nothing falls back to the setting.
    let zero = t.node("core.math", &[("does", Value::text("Divide")), ("a", float(1.0))]);
    assert_eq!(t.output(&zero, "result", 0).map(|d| matches!(d, Data::Number(n) if n.is_finite())), Some(false));
}

#[test]
fn a_peg_can_be_read_anywhere_and_follows_what_moves_its_drawing() {
    let mut t = Test::new();
    // The drawing on frame 6 has no peg, so it stays where it was.
    let arm = t.drawings("arm", &[(0, &[("hand", [10.0, 0.0])]), (4, &[("hand", [20.0, 0.0])]), (6, &[])]);
    let turn = t.node("core.transform", &[("rotation", float(90.0)), ("scaleX", float(2.0)), ("scaleY", float(2.0))]);
    let slide = t.node("core.transform", &[("x", float(100.0))]);
    t.act(|s| Ok(cmd::connect(s, &arm, &turn, "image")));
    t.act(|s| Ok(cmd::connect(s, &turn, &slide, "image")));
    let get = t.node("core.getPeg", &[("peg", cmd::peg_reference(&arm, "hand"))]);
    let read = |t: &Test, frame| ["x", "y", "angle", "scale"].map(|n| t.number(&get, n, frame).round() as i32);
    assert_eq!(read(&t, 0), [100, 20, 90, 2]);
    assert_eq!((read(&t, 4), read(&t, 9)), ([100, 40, 90, 2], [100, 40, 90, 2]));
    // Seen from the middle of the way.
    t.wire(&turn, "image", &get, "from");
    assert_eq!(read(&t, 4), [0, 40, 90, 2]);
    t.wire(&arm, "image", &get, "from");
    assert_eq!(read(&t, 4), [20, 0, 0, 1]);
    assert_eq!(t.problems(4), [""; 0]);

    // Renaming changes the drawings and the nodes that use it.
    t.act(|s| cmd::rename_peg(s, &arm, "hand", "wrist"));
    assert_eq!((read(&t, 4), cmd::pegs_on(t.e.scene(), &arm)), ([20, 0, 0, 1], vec!["wrist".to_string()]));
    assert_eq!(cmd::rename_peg(t.e.scene(), &arm, "wrist", " "), Err(cmd::Refused::BadPegName));
    t.act(|s| cmd::set_param(s, &get, "peg", cmd::peg_reference(&arm, "elbow")));
    let user = t.node("core.point", &[("x", float(3.0))]);
    t.wire(&get, "x", &user, "x");
    assert_eq!(t.output(&user, "point", 0), Some(Data::Point([3.0, 0.0])));
    // Where the drawing isn't shown, there is no peg.
    assert_eq!(t.output(&get, "peg", 45), None);
}

#[test]
fn something_can_follow_a_peg_from_where_it_was_drawn() {
    let mut t = Test::new();
    let arm = t.drawings("arm", &[(0, &[("hand", [10.0, 0.0])]), (4, &[("hand", [30.0, 5.0])])]);
    let sword = t.drawings("sword", &[]);
    let turn = t.node("core.transform", &[]);
    t.act(|s| Ok(cmd::connect(s, &arm, &turn, "image")));
    t.act(|s| cmd::add_keys(s, &turn, &[("rotation", 0.0)], 4));
    t.act(|s| cmd::add_keys(s, &turn, &[("rotation", 90.0)], 8));
    let mut node = Node::new(cmd::FOLLOW_PEG);
    node.params = vec![("rest".into(), float(1.0))];
    let peg = cmd::peg_reference(&arm, "hand");
    let follow = t.run(|s| cmd::follow_peg(s, &sword, node.clone(), "peg", peg.clone()));
    near(t.shows(&sword, [12.0, 1.0], 0), [12.0, 1.0]);
    near(t.shows(&sword, [12.0, 1.0], 4), [32.0, 6.0]);
    // The hand has turned to (-5, 30), and what was right of it is now below.
    near(t.shows(&sword, [12.0, 1.0], 8), [-6.0, 32.0]);
    t.act(|s| cmd::set_param(s, &follow, "rotation", Value::Bool(false)));
    near(t.shows(&sword, [12.0, 1.0], 8), [-3.0, 31.0]);
    t.act(|s| cmd::set_values(s, &follow, &[("active", 50.0)], None));
    near(t.shows(&sword, [10.0, 0.0], 4), [20.0, 2.5]);
    assert_eq!(t.problems(8), [""; 0]);
    // It still goes to the picture, in one step.
    assert_eq!(t.c.compile(t.e.scene(), &BTreeMap::new(), 0).layers.len(), 2);

    // A drawing can follow its own peg. That ends in front of the node itself.
    let own = t.run(|s| cmd::follow_peg(s, &arm, node, "peg", peg));
    near(t.shows(&arm, [30.0, 5.0], 4), t.c.to_picture(&t.c.route(t.e.scene(), &own, 4).unwrap(), [50.0, 10.0]).unwrap());
    assert_eq!(t.problems(4), [""; 0]);
}

#[test]
fn a_spring_overshoots_and_comes_to_rest() {
    let mut t = Test::new();
    let head = t.drawings("head", &[(0, &[("ear", [0.0, 0.0])]), (5, &[("ear", [100.0, 0.0])])]);
    let ear = t.drawings("ear", &[]);
    let spring = t.run(|s| cmd::follow_peg(s, &ear, Node::new("core.spring"), "peg", cmd::peg_reference(&head, "ear")));
    let x: Vec<f32> = (0..40).map(|f| t.shows(&ear, [0.0; 2], f)[0]).collect();
    assert_eq!(x[..5], [0.0; 5]);
    assert!(x[5] > 5.0 && x[5] < 40.0 && x[6] > x[5], "it starts late: {x:?}");
    assert!(x.iter().any(|x| *x > 110.0), "it goes too far: {x:?}");
    // The same in any order, and by its output.
    let again = Test { e: Editor::new(t.e.scene().clone()), c: Compiler::new(Registry::builtin()) };
    for f in [30, 7, 12] {
        assert_eq!(again.shows(&ear, [0.0; 2], f)[0], x[f as usize]);
    }
    let Some(Data::Peg(peg)) = t.output(&spring, "springy", 12) else { panic!() };
    assert_eq!(peg.at[0], x[12]);
    // Without inertia it only follows late, and without tension not at all.
    t.act(|s| cmd::set_values(s, &spring, &[("inertia", 0.0), ("tension", 50.0)], None));
    near(t.shows(&ear, [0.0; 2], 5), [50.0, 0.0]);
    near(t.shows(&ear, [0.0; 2], 6), [75.0, 0.0]);
    t.act(|s| cmd::set_values(s, &spring, &[("active", 0.0)], None));
    near(t.shows(&ear, [0.0; 2], 6), [100.0, 0.0]);
}

#[test]
fn a_two_point_constraint_stays_on_both_pegs() {
    let mut t = Test::new();
    let body = t.drawings("body", &[(0, &[("hip", [0.0, 0.0]), ("foot", [0.0, 100.0])]), (5, &[("hip", [50.0, 10.0]), ("foot", [250.0, 10.0])])]);
    let leg = t.drawings("leg", &[]);
    let hold = t.run(|s| cmd::follow_peg(s, &leg, Node::new("core.twoPoints"), "first", cmd::peg_reference(&body, "hip")));
    t.act(|s| cmd::set_param(s, &hold, "second", cmd::peg_reference(&body, "foot")));
    near(t.shows(&leg, [7.0, 50.0], 0), [7.0, 50.0]);
    for (from, to) in [([0.0, 0.0], [50.0, 10.0]), ([0.0, 100.0], [250.0, 10.0]), ([0.0, 50.0], [150.0, 10.0])] {
        near(t.shows(&leg, from, 5), to);
    }
    // Twice as long, so half as wide.
    near(t.shows(&leg, [10.0, 0.0], 5), [50.0, 5.0]);
    t.act(|s| cmd::set_values(s, &hold, &[("volume", 0.0)], None));
    near(t.shows(&leg, [10.0, 0.0], 5), [50.0, 0.0]);
    // Tools go back the same way.
    let route = t.c.route(t.e.scene(), &leg, 5).unwrap();
    near(t.c.to_drawing(&route, [150.0, 0.0]).unwrap(), [10.0, 50.0]);
    assert_eq!(t.problems(5), [""; 0]);
}

fn png(size: [u32; 2], pixels: &[[u8; 4]]) -> Vec<u8> {
    let mut out = vec![];
    let mut encoder = png::Encoder::new(&mut out, size[0], size[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&pixels.concat()).unwrap();
    out
}

#[test]
fn colors_follow_the_picture_of_a_color_model() {
    let dir = std::env::temp_dir().join(format!("studio-colors-{}", Id::new("t")));
    std::fs::create_dir_all(&dir).unwrap();
    let (red, blue, green) = ([255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]);
    let file = dir.join("Hero Day.png");
    std::fs::write(&file, png([2, 1], &[red, blue])).unwrap();
    let mut images = Images::load(&dir);
    let id = images.add(&dir, &file).unwrap();
    assert_eq!((id.as_str(), images.add(&dir, &file).unwrap() == id, images.all().len()), ("model-hero-day", true, 1));

    let mut t = Test::new();
    t.c.set_images(images.all().clone());
    let models = BTreeMap::new();
    let swatches = t.c.swatches(&models);
    let picker = t.c.registry().picker("core.model", 1).unwrap();
    // Changing to it finds the closest color, and a click picks another one.
    let params = picker.start([0.9, 0.0, 0.1, 1.0], &swatches);
    assert_eq!(picker.resolve(&params, &swatches).unwrap(), [1.0, 0.0, 0.0, 1.0]);
    let params = picker.input(&params, &PickerInput::Point { id: 1, at: [1.7, 0.2] }, &swatches).unwrap();
    let color = Color::Picked { picker: "core.model".into(), version: 1, params };
    assert_eq!(swatches.resolve(&color).unwrap(), [0.0, 0.0, 1.0, 1.0]);
    // It survives being saved.
    assert_eq!(Color::read(color.write()).unwrap(), color);

    let layer = t.drawings("a", &[]);
    let point = StrokePoint { path: PathPoint::default(), width: 2.0 };
    t.act(|s| cmd::draw_stroke(s, &layer, 0, Stroke { id: Id::new("s"), color: color.clone(), points: vec![point], pencil: None, brush: vec![], extra: vec![] }, false));
    let solid = t.node("core.solid", &[("color", color.write())]);
    t.act(|s| Ok(cmd::connect(s, &solid, &cmd::composite(s, &Id::root()).unwrap(), "image")));
    let shown = |t: &mut Test| {
        let frame = t.c.compile(t.e.scene(), &BTreeMap::new(), 0);
        let slot = frame.slots[frame.layers.iter().find(|l| f32::from_bits(frame.params[frame.slots[l.slot as usize] as usize + 3]) == 1.0).unwrap().slot as usize] as usize;
        (frame.shapes[0].color, [0, 1, 2, 3].map(|i| f32::from_bits(frame.params[slot + i])), frame.problems.len())
    };
    assert_eq!(shown(&mut t), ([0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 1.0, 1.0], 0));
    // Painting over the picture changes everything that uses it.
    assert!(!images.refresh(&dir));
    std::fs::write(dir.join("color-models/model-hero-day.png"), png([3, 1], &[red, green, red])).unwrap();
    assert!(images.refresh(&dir));
    t.c.set_images(images.all().clone());
    assert_eq!(shown(&mut t), ([0.0, 1.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], 0));
    // Without the picture it is reported, and hard to overlook.
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(images.refresh(&dir));
    t.c.set_images(images.all().clone());
    let (stroke, _, problems) = shown(&mut t);
    assert_eq!((stroke, problems), ([1.0, 0.0, 1.0, 1.0], 1));
}

#[test]
fn drawing_tools_work_through_the_node_api() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[]), (5, &[])]);
    let part = |t: &Test, kind: &str| {
        let scene = t.e.scene();
        let block = &scene.blocks[&scene.layers[&layer].blocks[0]];
        scene.groups[&block.places].nodes.iter().find(|n| scene.nodes[*n].kind == kind).unwrap().clone()
    };
    let values: Object = vec![("size".into(), float(10.0)), ("lightest".into(), float(50.0))];
    let apply = |t: &mut Test, frame: i32, kind: &str, tool: &str, f: &dyn Fn(&Compiler, &Use, &Effect) -> Changes| {
        let node = part(t, kind);
        t.c.set_tool(Some((node.clone(), tool.into())));
        let scene = t.e.scene().clone();
        let effect = scene.effect_inside(&layer, &node, frame).unwrap();
        let cel = effect.cel.unwrap().clone();
        let changes = f(&t.c, &Use { tool_values: &values, ..Use::new(&scene) }, &effect);
        if let Some(art) = changes.art.clone() {
            t.act(|s| cmd::edit_art(s, &cel, changes.label.unwrap(), |a| *a = art));
        }
        (t.e.scene().cels[&cel].art.clone().unwrap(), changes)
    };
    let at = |x: f32, y: f32, pressure| Pointer { action: Action::Drag, at: [x, y], pressure, shift: false, ctrl: false };
    // Pressure reaches the brush.
    let (art, _) = apply(&mut t, 0, "core.stroke", "brush", &|c, u, e| {
        let mut gesture = c.gesture(u, e).unwrap();
        let line: Vec<Pointer> = (0..50).map(|i| at(i as f32 * 4.0, 0.0, Some(1.0))).collect();
        c.gesture_pen(u, e, &mut *gesture, &line);
        assert!(c.gesture_preview(u, e, &mut *gesture).stroke.is_some());
        c.gesture_finish(u, e, gesture)
    });
    assert_eq!((art.strokes.len(), art.strokes[0].points[0].width), (1, 10.0));
    // The first peg gets a name. On the next drawing, the same one comes first.
    let press = |c: &Compiler, u: &Use, e: &Effect| c.pointer(u, e, &Pointer { action: Action::Press, ..at(3.0, 4.0, None) });
    let names = |art: &Art| art.pegs.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&apply(&mut t, 0, "core.drawingPeg", "peg", &press).0), ["peg-1"]);
    t.act(|s| cmd::rename_peg(s, &layer, "peg-1", "hand"));
    assert_eq!(names(&apply(&mut t, 0, "core.drawingPeg", "peg", &press).0), ["hand", "peg-1"]);
    assert_eq!(names(&apply(&mut t, 5, "core.drawingPeg", "peg", &press).0), ["hand"]);
    let (art, _) = apply(&mut t, 0, "core.drawingPeg", "peg", &|c, u, e| {
        assert_eq!(c.overlay(u, e).handles.iter().map(|h| &*h.name).collect::<Vec<_>>(), ["hand", "peg-1"]);
        c.drag(u, e, &Drag { handle: 1, to: [50.0, 60.0], shift: false, ctrl: false })
    });
    assert_eq!(art.pegs[1].at, [50.0, 60.0]);
    let (_, changes) = apply(&mut t, 0, "core.drawingPeg", "peg", &|c, u, e| c.field(u, e, "name 1", &FieldInput::Text("elbow".into())));
    assert_eq!(changes.rename_peg, Some(("peg-1".into(), "elbow".into())));
    // Copying takes what the node holds, and each node only takes its own.
    let node = part(&t, "core.stroke");
    let copied = t.c.copy(&Use::new(t.e.scene()), &t.e.scene().effect_inside(&layer, &node, 0).unwrap()).unwrap();
    let (art, _) = apply(&mut t, 5, "core.stroke", "brush", &|c, u, e| c.paste(u, e, &copied));
    assert_eq!((art.strokes.len(), names(&art)), (1, vec!["hand".to_string()]));
    for (kind, tool) in [("core.fill", "fill"), ("core.drawingPeg", "peg")] {
        assert!(apply(&mut t, 5, kind, tool, &|c, u, e| c.paste(u, e, &copied)).1.say.is_some());
    }
    let node = part(&t, "core.drawingPeg");
    let copied = t.c.copy(&Use::new(t.e.scene()), &t.e.scene().effect_inside(&layer, &node, 0).unwrap()).unwrap();
    let (art, _) = apply(&mut t, 5, "core.drawingPeg", "peg", &|c, u, e| c.paste(u, e, &copied));
    assert_eq!((art.strokes.len(), names(&art)), (1, vec!["hand".to_string(), "peg-1".into()]));
    let (art, _) = apply(&mut t, 5, "core.stroke", "brush", &|c, u, e| c.clear(u, e));
    assert!(art.strokes.is_empty() && art.pegs.len() == 2);
    let (art, _) = apply(&mut t, 5, "core.drawingPeg", "peg", &|c, u, e| c.clear(u, e));
    assert!(art.pegs.is_empty());
}

#[test]
fn a_pencil_keeps_its_opacity_when_it_is_erased() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[])]);
    let (node, _) = t.e.scene().nodes.iter().find(|(_, n)| n.kind == cmd::STROKE).map(|(id, n)| (id.clone(), n.clone())).unwrap();
    let values: Object = vec![("size".into(), float(6.0)), ("faintest".into(), float(0.0)), ("lightest".into(), float(100.0)), ("softness".into(), float(40.0)), ("eraser".into(), float(20.0))];
    let run = |t: &mut Test, tool: &str, path: &[(f32, f32, Option<f32>)]| {
        t.c.set_tool(Some((node.clone(), tool.into())));
        let scene = t.e.scene().clone();
        let effect = scene.effect_inside(&layer, &node, 0).unwrap();
        let with = Use { tool_values: &values, scale: 2.0, ..Use::new(&scene) };
        let mut gesture = t.c.gesture(&with, &effect).unwrap();
        let pen: Vec<Pointer> = path.iter().map(|(x, y, pressure)| Pointer { action: Action::Drag, at: [*x, *y], pressure: *pressure, shift: false, ctrl: false }).collect();
        t.c.gesture_pen(&with, &effect, &mut *gesture, &pen);
        let art = t.c.gesture_finish(&with, &effect, gesture).art.unwrap();
        let cel = effect.cel.unwrap().clone();
        t.act(|s| cmd::edit_art(s, &cel, "", |a| *a = art));
        t.e.scene().cels[&cel].art.clone().unwrap()
    };
    let line: Vec<_> = (0..=100).map(|i| (i as f32 * 4.0, 0.0, Some(i as f32 / 100.0))).collect();
    let art = run(&mut t, "brush", &line);
    let stroke = &art.strokes[0];
    // The size is that of the picture, where the drawing shows at half its size.
    assert_eq!(stroke.pencil, Some(12.0));
    let (first, last) = (stroke.points[0].width, stroke.points.last().unwrap().width);
    assert!(first < 0.01 && (last - 1.0).abs() < 0.01 && !stroke.brush.is_empty(), "{first} {last}");
    // The eraser cuts it in two, and leaves the opacity of the rest alone.
    let art = run(&mut t, "eraser", &[(200.0, -50.0, None), (200.0, 50.0, None)]);
    assert_eq!(art.strokes.len(), 2);
    let end = art.strokes[0].points.last().unwrap();
    assert!((end.path.position[0] - 174.0).abs() < 0.5 && (end.width - 174.0 / 400.0).abs() < 0.03, "{end:?}");
    assert!(art.strokes.iter().all(|s| s.pencil == Some(12.0)));
}

#[test]
fn a_drawing_peg_works_through_what_changes_its_drawing() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[("hand", [10.0, 0.0])]), (5, &[("hand", [20.0, 0.0])])]);
    let slide = t.node("core.transform", &[("x", float(100.0))]);
    t.act(|s| Ok(cmd::connect(s, &layer, &slide, "image")));
    let scene = t.e.scene();
    let peg = scene.nodes.iter().find(|(_, n)| n.kind == cmd::DRAWING_PEG).unwrap().0.clone();
    // It has no picture itself, so it goes the way of the strokes.
    let route = t.c.route_inside(scene, &layer, &peg, 0).unwrap();
    near(t.c.to_picture(&route, [10.0, 0.0]).unwrap(), [110.0, 0.0]);
    let shown = |frame| {
        let effect = scene.effect_inside(&layer, &peg, frame).unwrap();
        t.c.overlay(&Use::new(scene), &effect).handles[0].at
    };
    // The pegs change on the same frames as the strokes.
    assert_eq!([0, 4, 5, 30].map(shown), [[10.0, 0.0], [10.0, 0.0], [20.0, 0.0], [20.0, 0.0]]);
    // Reading the peg still works if the drawing has no such node.
    t.act(|s| cmd::remove_items(s, std::slice::from_ref(&peg), false));
    let get = t.node("core.getPeg", &[("peg", cmd::peg_reference(&layer, "hand"))]);
    assert_eq!(t.number(&get, "x", 5), 120.0);
}

#[test]
fn pegs_leave_a_drawing_through_its_composite_or_not_at_all() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[("hand", [10.0, 0.0])])]);
    let get = t.node("core.getPeg", &[("peg", cmd::peg_reference(&layer, "hand"))]);
    assert_eq!(t.number(&get, "x", 0), 10.0);
    let into = t.e.scene().wires.iter().find(|(_, w)| w.output == cmd::PEGS && w.socket == cmd::PEGS).unwrap().0.clone();
    t.act(|s| cmd::disconnect(s, &into));
    assert!(!matches!(t.output(&get, "x", 0), Some(Data::Number(n)) if n == 10.0));
}

#[test]
fn pegs_go_along_with_a_picture_and_can_be_read_anywhere_on_the_way() {
    let mut t = Test::new();
    t.e.set_catalog(Registry::builtin().catalog().into());
    let root = Id::root();
    let layer = t.drawings("a", &[(0, &[("elbow", [5.0, 0.0]), ("hand", [10.0, 0.0])])]);
    let other = t.drawings("b", &[(0, &[("foot", [1.0, 2.0])])]);
    let [slide, grow] = [("x", 100.0), ("x", 1000.0)].map(|(name, by)| t.node("core.transform", &[(name, float(by))]));
    t.act(|s| Ok(cmd::connect(s, &layer, &slide, "image")));
    t.act(|s| Ok(cmd::connect(s, &slide, &grow, "image")));
    let drawing = t.e.scene().placed_on(&layer)[0].clone();
    let inside = cmd::composite(t.e.scene(), &drawing).unwrap();
    let get = t.node("core.getPeg", &[]);
    let at = |t: &Test| t.number(&get, "x", 0);
    let used = |t: &Test| t.e.scene().nodes[&get].params.iter().find_map(|(_, v)| cmd::read_peg_reference(v)).map(|p| p.1);
    // The place is the one at that point: in the drawing, and after each transform.
    for (from, x) in [(&inside, 5.0), (&drawing, 5.0), (&slide, 105.0), (&grow, 1105.0)] {
        t.act(|s| cmd::connect_value(s, from, IMAGE, &get, "peg"));
        assert_eq!((at(&t), used(&t).as_deref()), (x, Some("elbow")));
    }
    t.act(|s| cmd::set_param(s, &get, "peg", cmd::peg_reference(&layer, "hand")));
    assert_eq!(at(&t), 1110.0);
    // Another point keeps the choice.
    t.act(|s| cmd::connect_value(s, &slide, IMAGE, &get, "peg"));
    assert_eq!((at(&t), used(&t).as_deref()), (110.0, Some("hand")));
    let names = |t: &Test| cmd::pegs_for(t.e.scene(), &get, "peg", "from").map(|all| all.into_iter().map(|p| p.1).collect::<Vec<_>>());
    assert_eq!(names(&t), Some(vec!["elbow".to_string(), "hand".into()]));
    // A composite has those of everything in it, and hands them on.
    let main = cmd::composite(t.e.scene(), &root).unwrap();
    t.act(|s| cmd::connect_value(s, &main, IMAGE, &get, "peg"));
    assert_eq!((names(&t).unwrap().len(), at(&t)), (3, 1110.0));
    t.act(|s| cmd::set_param(s, &get, "peg", cmd::peg_reference(&other, "foot")));
    assert_eq!(at(&t), 1.0);
    // Taking the wire away leaves nothing.
    let wire = t.e.scene().wires.iter().find(|(_, w)| w.to == get).unwrap().0.clone();
    t.act(|s| cmd::disconnect(s, &wire));
    assert_eq!((names(&t), used(&t), t.output(&get, "x", 0)), (None, None, None));

    // Another drawing on the layer has them too.
    let block = t.e.scene().layers[&layer].blocks[0].clone();
    t.act(|s| cmd::resize_block(s, &block, 5));
    t.run(|s| cmd::add_drawing(s, &layer, 5));
    let cel = t.e.scene().cel_at(&layer, 5).unwrap().clone();
    t.act(|s| cmd::edit_art(s, &cel, "", |a| a.pegs = vec![Peg { name: "elbow".into(), at: [7.0, 0.0], extra: vec![] }]));
    t.act(|s| cmd::connect_value(s, &drawing, IMAGE, &get, "peg"));
    assert_eq!([0, 5].map(|f| t.number(&get, "x", f)), [5.0, 7.0]);

    // What follows a peg takes a picture as well.
    let follow = t.node(cmd::FOLLOW_PEG, &[("rest", float(1.0))]);
    t.act(|s| Ok(cmd::connect(s, &other, &follow, "image")));
    t.act(|s| cmd::connect_value(s, &slide, IMAGE, &follow, "peg"));
    near(t.shows(&other, [0.0, 0.0], 0), [0.0, 0.0]);
    near(t.shows(&other, [0.0, 0.0], 5), [2.0, 0.0]);
    // Without the wire into the composite, the picture has none.
    let peg = t.e.scene().nodes.iter().find(|(id, n)| n.kind == cmd::DRAWING_PEG && cmd::parent(t.e.scene(), id).as_ref() == Some(&drawing)).unwrap().0.clone();
    let into = t.e.scene().wires.iter().find(|(_, w)| w.from == peg).unwrap().0.clone();
    t.act(|s| cmd::disconnect(s, &into));
    assert!(t.output(&get, "x", 0).is_none());
}

#[test]
fn a_path_is_drawn_closed_edited_and_travelled() {
    let mut t = Test::new();
    let ball = t.drawings("ball", &[]);
    let mut follow = Node::new(cmd::FOLLOW_PEG);
    follow.params = vec![("rest".into(), float(1.0))];
    let peg = t.run(|s| cmd::follow_node(s, &ball, follow, "peg", Node::new("core.pathPeg"), "peg"));
    let pen = |t: &mut Test, tool: Option<&str>, action: Action, at: [f32; 2], shift: bool| {
        let scene = t.e.scene().clone();
        let with = Use { tool, ..Use::new(&scene) };
        let changes = t.c.pointer(&with, &scene.effect_at(&peg, 0).unwrap(), &Pointer { action, at, pressure: None, shift, ctrl: false });
        t.act(|s| cmd::change_node(s, &peg, &changes.change, 0));
        changes
    };
    let first = |t: &Test| t.c.first_tool(&Use::new(t.e.scene()), &t.e.scene().effect_at(&peg, 0).unwrap());
    assert_eq!((first(&t), t.output(&peg, "peg", 0)), (Some("draw"), None));
    near(t.shows(&ball, [3.0, 4.0], 0), [3.0, 4.0]);
    for at in [[0.0, 0.0], [100.0, 0.0], [200.0, 0.0]] {
        pen(&mut t, Some("draw"), Action::Press, at, false);
        pen(&mut t, Some("draw"), Action::Release, at, false);
    }
    assert_eq!(pen(&mut t, Some("draw"), Action::Accept, [0.0; 2], false).tool, Some(None));
    assert_eq!(first(&t), None);

    // The progress is a setting like any other, with keyframes and curves.
    t.act(|s| cmd::add_keys(s, &peg, &[("progress", 0.0)], 0));
    t.act(|s| cmd::add_keys(s, &peg, &[("progress", 100.0)], 20));
    t.act(|s| cmd::set_ease(s, &[(peg.clone(), 0)], None, Ease::Sharp));
    near(t.shows(&ball, [3.0, 4.0], 0), [3.0, 4.0]);
    near(t.shows(&ball, [3.0, 4.0], 5), [53.0, 4.0]);
    near(t.shows(&ball, [3.0, 4.0], 40), [203.0, 4.0]);
    t.act(|s| cmd::set_expression(s, &(peg.clone(), "progress".into(), 0), 0.0, "loop(10) * 100"));
    near(t.shows(&ball, [3.0, 4.0], 15), [103.0, 4.0]);
    assert_eq!(t.problems(15), [""; 0]);
    t.act(|s| cmd::remove_keys(s, &[(peg.clone(), 0), (peg.clone(), 20)], None));

    // Dragging the peg changes the progress, wherever its user shows.
    let handles = |t: &Test| t.c.overlay(&Use::new(t.e.scene()), &t.e.scene().effect_at(&peg, 0).unwrap()).handles;
    assert_eq!(handles(&t).last().unwrap().id, 0);
    let to = |t: &Test, handle: usize, to: [f32; 2]| t.c.drag(&Use::new(t.e.scene()), &t.e.scene().effect_at(&peg, 0).unwrap(), &Drag { handle, to, shift: false, ctrl: false });
    let Changes { change, .. } = to(&t, 0, [150.0, 30.0]);
    assert_eq!(change.numbers, [("progress".to_string(), 75.0)]);
    let slide = t.node("core.transform", &[("y", float(50.0))]);
    let follower = t.e.scene().nodes.iter().find(|(_, n)| n.kind == cmd::FOLLOW_PEG).unwrap().0.clone();
    t.act(|s| Ok(cmd::connect(s, &follower, &slide, "image")));
    let route = t.c.route(t.e.scene(), &peg, 0).unwrap();
    near(t.c.to_picture(&route, [0.0, 0.0]).unwrap(), [0.0, 50.0]);

    // A click on the path adds a point that changes nothing. Points can move.
    let points = |t: &Test| handles(t).iter().filter(|h| h.look == Look::Point).map(|h| h.at).collect::<Vec<_>>();
    pen(&mut t, Some("points"), Action::Press, [50.0, 3.0], false);
    assert_eq!(points(&t).len(), 4);
    near(points(&t)[1], [50.0, 0.0]);
    let moved = to(&t, 1 + 3, [50.0, 40.0]);
    t.act(|s| cmd::change_node(s, &peg, &moved.change, 0));
    near(points(&t)[1], [50.0, 40.0]);
    pen(&mut t, Some("points"), Action::DoublePress, [50.0, 40.0], false);
    pen(&mut t, Some("points"), Action::Press, [300.0, 0.0], false);
    assert_eq!(points(&t).len(), 4);

    // Clicking the first point closes a new path.
    for at in [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]] {
        pen(&mut t, Some("draw"), Action::Press, at, true);
    }
    let done = pen(&mut t, Some("draw"), Action::Press, [2.0, 2.0], false);
    assert_eq!((done.tool, points(&t).len()), (Some(None), 4));
    t.act(|s| cmd::set_values(s, &peg, &[("progress", 87.5)], None));
    let Some(Data::Peg(at)) = t.output(&peg, "peg", 0) else { panic!() };
    near(at.at, [0.0, 50.0]);
    assert_eq!(at.angle.round(), -90.0);
}

/// A Peg that moves 10 to the right, for a Timed Transform on a layer. Returns the
/// Timed Transform and the Peg.
fn steps(t: &mut Test, layer: &Id, rest: i32, more: &[(&str, Value)]) -> (Id, Id) {
    let mut params = vec![("rest", float(rest as f32 + 1.0))];
    params.extend(more.iter().cloned());
    let step = t.node(cmd::TIMED_TRANSFORM, &params);
    let peg = t.node(cmd::PEG, &[("x", float(10.0))]);
    t.act(|s| Ok(cmd::connect(s, layer, &step, "image")));
    t.wire(&peg, "transformation", &step, "each");
    (step, peg)
}
fn drawing(t: &Test, layer: &Id) -> Id {
    t.e.scene().placed_on(layer)[0].clone()
}
/// How far to the right a layer is on some frames.
fn right(t: &Test, layer: &Id, frames: impl IntoIterator<Item = i32>) -> Vec<f32> {
    frames.into_iter().map(|f| t.shows(layer, [0.0; 2], f)[0].round() + 0.0).collect()
}

#[test]
fn each_new_drawing_moves_a_picture_once_more() {
    let mut t = Test::new();
    t.e.set_catalog(Arc::new(Registry::builtin().catalog()));
    let layer = t.drawings("legs", &[(0, &[]), (4, &[]), (8, &[]), (12, &[])]);
    let (step, _) = steps(&mut t, &layer, 0, &[]);
    // Nothing says when.
    assert_eq!(right(&t, &layer, [0, 9]), [0.0, 0.0]);
    let group = drawing(&t, &layer);
    t.wire(&group, TIMING, &step, "when");
    assert_eq!(right(&t, &layer, [0, 3, 4, 7, 8, 12, 30]), [0.0, 0.0, 10.0, 10.0, 20.0, 30.0, 30.0]);
    assert_eq!(t.problems(9), [""; 0]);
    // Another rest frame takes back what came before it.
    let set = |t: &mut Test, name: &str, n: f32| t.act(|s| cmd::set_param(s, &step, name, float(n)));
    set(&mut t, "rest", 9.0);
    assert_eq!(right(&t, &layer, [0, 4, 8, 12]), [-20.0, -10.0, 0.0, 10.0]);
    // An offset only changes when it happens. The rest frame stays as it was drawn.
    set(&mut t, "rest", 1.0);
    set(&mut t, "offset", -1.0);
    assert_eq!(right(&t, &layer, [0, 2, 3, 6, 7, 11]), [0.0, 0.0, 10.0, 10.0, 20.0, 30.0]);
    set(&mut t, "offset", 2.0);
    assert_eq!(right(&t, &layer, [0, 5, 6, 9, 10]), [0.0, 0.0, 10.0, 10.0, 20.0]);
    set(&mut t, "offset", -5.0);
    assert_eq!(right(&t, &layer, [0, 3, 7]), [0.0, 10.0, 20.0]);
    // Tools find their way back through it.
    let route = t.c.route(t.e.scene(), &layer, 7).unwrap();
    near(t.c.to_drawing(&route, [25.0, 3.0]).unwrap(), [5.0, 3.0]);
}

#[test]
fn the_timing_also_comes_from_the_brush_inside_a_drawing() {
    let mut t = Test::new();
    let layer = t.drawings("legs", &[(0, &[]), (4, &[])]);
    let (step, _) = steps(&mut t, &layer, 0, &[]);
    let brush = t.e.scene().nodes_in(&drawing(&t, &layer)).into_iter().find(|n| t.e.scene().nodes[*n].kind == cmd::STROKE).unwrap().clone();
    t.wire(&brush, TIMING, &step, "when");
    assert_eq!(right(&t, &layer, [3, 4]), [0.0, 10.0]);
}

#[test]
fn turns_sizes_and_strength_add_up_around_a_pivot_that_goes_along() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[]), (1, &[]), (2, &[])]);
    let (step, peg) = steps(&mut t, &layer, 0, &[]);
    let group = drawing(&t, &layer);
    t.wire(&group, TIMING, &step, "when");
    for (name, n) in [("rotation", 45.0), ("scaleX", 2.0), ("scaleY", 2.0), ("pivotX", 100.0), ("pivotY", 50.0)] {
        t.act(|s| cmd::set_param(s, &peg, name, float(n)));
    }
    // The pivot goes straight on, although everything turns.
    near(t.shows(&layer, [100.0, 50.0], 2), [120.0, 50.0]);
    near(t.shows(&layer, [101.0, 50.0], 2), [120.0, 54.0]);
    t.act(|s| cmd::set_param(s, &step, "strength", float(50.0)));
    near(t.shows(&layer, [100.0, 50.0], 2), [110.0, 50.0]);
    let half = 2.0 * std::f32::consts::FRAC_1_SQRT_2;
    near(t.shows(&layer, [101.0, 50.0], 2), [110.0 + half, 50.0 + half]);
    // With keyframes, it comes and goes.
    t.act(|s| cmd::add_keys(s, &step, &[("strength", 0.0)], 1));
    t.act(|s| cmd::add_keys(s, &step, &[("strength", 100.0)], 2));
    near(t.shows(&layer, [101.0, 50.0], 1), [101.0, 50.0]);
    near(t.shows(&layer, [101.0, 50.0], 2), [120.0, 54.0]);
    // A size of nothing shows nothing, and taking it back doesn't break anything.
    t.act(|s| cmd::set_param(s, &peg, "scaleX", float(0.0)));
    t.act(|s| cmd::set_param(s, &step, "rest", float(3.0)));
    for frame in 0..3 {
        t.problems(frame);
    }
}

#[test]
fn a_peg_with_keyframes_gives_each_step_what_it_has_then() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[]), (4, &[]), (8, &[])]);
    let (step, peg) = steps(&mut t, &layer, 0, &[]);
    let group = drawing(&t, &layer);
    t.wire(&group, TIMING, &step, "when");
    t.act(|s| cmd::add_keys(s, &peg, &[("x", 10.0)], 4));
    t.act(|s| cmd::add_keys(s, &peg, &[("x", 50.0)], 8));
    assert_eq!(right(&t, &layer, [3, 4, 7, 8]), [0.0, 10.0, 10.0, 60.0]);
    // It is also a place, so other things can follow it.
    assert!(matches!(t.output(&peg, "peg", 4), Some(Data::Peg(p)) if p.at == [10.0, 0.0]));
    // But a place isn't a movement.
    t.e.set_catalog(Arc::new(Registry::builtin().catalog()));
    assert!(matches!(cmd::connect_value(t.e.scene(), &peg, "peg", &step, "each"), Err(cmd::Refused::WrongType { .. })));
}

#[test]
fn loops_blanks_and_later_drawings_count_as_they_show() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[]), (2, &[])]);
    let block = t.e.scene().layers[&layer].blocks[0].clone();
    t.act(|s| cmd::resize_block(s, &block, 4));
    let (step, _) = steps(&mut t, &layer, 0, &[]);
    let group = drawing(&t, &layer);
    t.wire(&group, TIMING, &step, "when");
    t.act(|s| cmd::set_looping(s, &block, true));
    t.act(|s| cmd::resize_block(s, &block, 8));
    // Each round has two new drawings.
    let count = |t: &Test, frame| {
        let scene = t.e.scene();
        let route = t.c.route(scene, &layer, frame).unwrap();
        t.c.to_picture(&route, [0.0; 2]).unwrap()[0]
    };
    assert_eq!([0, 2, 4, 6, 7].map(|f| count(&t, f)), [0.0, 10.0, 20.0, 30.0, 30.0]);
    // A new drawing after a gap gives its timing as well, and the gap is no step.
    let second = t.run(|s| cmd::cel_for_stroke(s, &layer, 12, true));
    assert!(t.e.scene().cels.contains_key(&second));
    assert_eq!(count(&t, 12), 40.0);
    assert_eq!(t.e.scene().wires.values().filter(|w| w.to == step && w.socket == "when").count(), 2);
    assert!(t.e.problems().is_empty());
}

#[test]
fn marks_do_the_same_without_a_drawing() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[])]);
    let (step, _) = steps(&mut t, &layer, 0, &[]);
    let marks = t.node(cmd::TIMING_MARKS, &[]);
    t.wire(&marks, cmd::MARKS, &step, "when");
    assert_eq!(right(&t, &layer, [0, 9]), [0.0, 0.0]);
    for frame in [3, 5, 6] {
        t.act(|s| cmd::add_list_key(s, &marks, cmd::MARKS, &Arc::default(), frame));
    }
    assert_eq!(right(&t, &layer, [0, 2, 3, 4, 5, 6, 30]), [0.0, 0.0, 10.0, 10.0, 20.0, 30.0, 30.0]);
    // They move like keyframes.
    t.act(|s| cmd::move_keys(s, &[(marks.clone(), 3)], 1, false));
    assert_eq!(right(&t, &layer, [3, 4]), [0.0, 10.0]);
    // Saving keeps them.
    let node = Node::read(t.e.scene().nodes[&marks].write()).unwrap();
    assert_eq!(node.keys[cmd::MARKS].iter().map(|k| k.frame).collect::<Vec<_>>(), [4, 5, 6]);
    // A drawing can't show marks.
    t.e.set_catalog(Arc::new(Registry::builtin().catalog()));
    let brush = t.e.scene().nodes.iter().find(|(_, n)| n.kind == cmd::STROKE).unwrap().0.clone();
    assert!(matches!(cmd::connect_value(t.e.scene(), &marks, cmd::MARKS, &brush, TIMING), Err(cmd::Refused::WrongType { .. })));
}

#[test]
fn a_block_of_the_effect_counts_what_came_before_it() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[]), (4, &[]), (8, &[])]);
    let effects = t.run(|s| cmd::add_layer(s, &Id::root(), "fx"));
    let step = Node { params: vec![("rest".into(), float(1.0))], ..Node::new(cmd::TIMED_TRANSFORM) };
    t.run(|s| cmd::add_node(s, &effects, step, 6, 10).map(|c| (c.0, ())));
    let step = t.e.scene().placed_on(&effects)[0].clone();
    let peg = t.node(cmd::PEG, &[("x", float(10.0))]);
    t.act(|s| cmd::set_always_active(s, &step, false));
    t.act(|s| Ok(cmd::connect(s, &layer, &step, "image")));
    t.wire(&peg, "transformation", &step, "each");
    let group = drawing(&t, &layer);
    t.wire(&group, TIMING, &step, "when");
    assert_eq!(right(&t, &layer, [5, 6, 8, 20]), [0.0, 10.0, 20.0, 0.0]);
}

#[test]
fn one_command_sets_up_steps() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[]), (4, &[])]);
    let node = |kind: &str, name: &str, n: f32| Node { params: vec![(name.into(), float(n))], ..Node::new(kind) };
    let new = || (node(cmd::TIMED_TRANSFORM, "rest", 1.0), node(cmd::PEG, "x", 10.0));
    let (step, peg) = new();
    t.run(|s| cmd::move_in_steps(s, &layer, step, peg, None));
    assert_eq!(right(&t, &layer, [3, 4]), [0.0, 10.0]);
    let (step, peg) = new();
    t.run(|s| cmd::move_in_steps(s, &layer, step, peg, Some((Node::new(cmd::TIMING_MARKS), 2))));
    assert_eq!(right(&t, &layer, [1, 2, 4]), [0.0, 10.0, 20.0]);
    assert_eq!(t.problems(4), [""; 0]);
}

#[test]
fn steps_add_up_through_a_long_loop() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[]), (2, &[])]);
    let block = t.e.scene().layers[&layer].blocks[0].clone();
    t.act(|s| cmd::resize_block(s, &block, 4));
    t.act(|s| cmd::set_looping(s, &block, true));
    t.act(|s| cmd::resize_block(s, &block, 3000));
    let (step, _) = steps(&mut t, &layer, 0, &[]);
    let group = drawing(&t, &layer);
    t.wire(&group, TIMING, &step, "when");
    let route = t.c.route(t.e.scene(), &layer, 2999).unwrap();
    assert_eq!(t.c.to_picture(&route, [0.0; 2]).unwrap()[0], 14990.0);
}

#[test]
fn a_peg_can_be_seen_between_effects_that_share_a_layer() {
    let mut t = Test::new();
    let layer = t.drawings("a", &[(0, &[("hand", [10.0, 0.0])])]);
    let effects = t.run(|s| cmd::add_layer(s, &Id::root(), "effects"));
    let slide = |by: f32| Node { params: vec![("x".into(), float(by))], ..Node::new("core.transform") };
    t.run(|s| cmd::add_node(s, &effects, slide(100.0), 0, 5));
    let first = t.e.scene().placed_on(&effects)[0].clone();
    t.act(|s| Ok(cmd::connect(s, &layer, &first, "image")));
    t.run(|s| cmd::add_node(s, &effects, slide(1000.0), 10, 5));
    t.act(|s| cmd::set_always_active(s, &first, true));
    let second = t.e.scene().placed_on(&effects)[1].clone();
    let get = t.node("core.getPeg", &[("peg", cmd::peg_reference(&layer, "hand"))]);
    assert_eq!(t.number(&get, "x", 12), 1110.0);
    for (from, x) in [(&first, 110.0), (&second, 1110.0)] {
        t.act(|s| cmd::connect_value(s, from, IMAGE, &get, "from"));
        assert_eq!(t.number(&get, "x", 12), x);
    }
}

#[test]
fn a_brush_node_says_what_its_tools_start_with() {
    let registry = Registry::builtin();
    let brush = registry.get(cmd::STROKE, 1).unwrap();
    let line = NamedColor { name: "Line".into(), space: "linear-srgb".into(), rgba: [0.1, 0.2, 0.3, 1.0], extra: vec![] };
    let model = ColorModel { colors: [(Id::parse("k-line").unwrap(), line)].into(), ..ColorModel::new("Hero") };
    let (models, images) = (BTreeMap::from([(Id::parse("cm-hero").unwrap(), model)]), BTreeMap::new());
    let compiler = { let mut c = Compiler::new(Registry::builtin()); c.set_images(images); c };
    let colors = compiler.swatches(&models);
    let start = |params: &[(&str, Value)]| brush.interact().tool_starting(&colors, &params.iter().map(|(name, v)| (name.to_string(), v.clone())).collect());
    let get = |values: &Object, name: &str| values.iter().find(|(key, _)| key == name).map(|v| v.1.clone());
    // Without anything, it goes by the color called "Line".
    let color = get(&start(&[]), "color").unwrap();
    assert_eq!(colors.resolve(&Color::read(color).unwrap()), Ok([0.1, 0.2, 0.3, 1.0]));
    assert_eq!(start(&[]).len(), 1);
    let blue = pickers::wheel([0.0, 0.0, 1.0, 1.0]).write();
    let named = |name: &str| Value::Object(vec![("name".into(), Value::text(name))]);
    let values = start(&[("color", blue.clone()), ("brush", named("Sketch pencil"))]);
    assert_eq!((get(&values, "color"), get(&values, "size"), get(&values, "grain")), (Some(blue), Some(float(5.0)), Some(Value::text("Paper"))));
    // One of the user's own has its values with it. One that nobody knows does nothing.
    let own = Value::Object(vec![("name".into(), Value::text("Mine")), ("values".into(), Value::Object(vec![("size".into(), float(33.0))]))]);
    assert_eq!(get(&start(&[("brush", own)]), "size"), Some(float(33.0)));
    assert_eq!(start(&[("brush", named("Nobody's")), ("brush", Value::Bool(true))]).len(), 1);

    let sketch: Object = vec![(cmd::SKETCH.into(), Value::Bool(true))];
    let keys = |params: &Object| brush.tools().iter().filter_map(|t| brush.interact().tool_key(params, t)).collect::<String>();
    assert_eq!((keys(&vec![]), keys(&sketch)), ("BEURKVY".into(), "SEURKVY".into()));
    assert_eq!((brush.title(&vec![]), brush.title(&sketch)), ("Brush", "Sketch"));
}
