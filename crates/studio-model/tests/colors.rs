use std::sync::Arc;
use studio_model::commands::{self as cmd, Refused};
use studio_model::*;

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

struct Test {
    e: Editor,
}

impl Test {
    /// A project with the groups "Hero", with three colors, and "Sky", with one.
    fn new() -> (Test, [Id; 2], [Id; 4]) {
        let mut t = Test { e: Editor::new(Scene::new("Shot", 48)) };
        let groups = ["Hero", "Sky"].map(|name| {
            let id = Id::new("cm");
            t.act(|c| Ok(cmd::add_color_group(c, &id, name)));
            id
        });
        let colors = [("Line", 0), ("Skin", 0), ("Hair", 0), ("Clouds", 1)].map(|(name, group)| {
            let id = Id::new("k");
            t.act(|c| cmd::add_color(c, &groups[group], &id, Some(name), RED));
            id
        });
        (t, groups, colors)
    }
    fn act(&mut self, f: impl FnOnce(&ColorModels) -> Result<Transaction, Refused>) {
        let change = f(&self.e.scene().colors).unwrap();
        self.e.apply(change).unwrap();
    }
    /// Every group with its colors, as they are listed.
    fn list(&self) -> String {
        let one = |m: &ColorModel| format!("{}: {}", m.name, m.sorted().iter().map(|c| &*c.1.name).collect::<Vec<_>>().join(" "));
        sorted_models(&self.e.scene().colors).into_iter().map(|(_, m)| one(m)).collect::<Vec<_>>().join(", ")
    }
}

#[test]
fn colors_are_listed_in_the_order_they_are_put_in() {
    let (mut t, [hero, sky], [line, _, hair, _]) = Test::new();
    assert_eq!(t.list(), "Hero: Line Skin Hair, Sky: Clouds");
    t.act(|c| cmd::move_color(c, &hair, &hero, 0));
    assert_eq!(t.list(), "Hero: Hair Line Skin, Sky: Clouds");
    t.act(|c| cmd::move_color(c, &hair, &hero, 2));
    assert_eq!(t.list(), "Hero: Line Hair Skin, Sky: Clouds");
    t.act(|c| cmd::move_color(c, &line, &hero, 99));
    t.act(|c| cmd::move_color_group(c, &sky, 0));
    assert_eq!(t.list(), "Sky: Clouds, Hero: Hair Skin Line");
    t.act(|c| cmd::move_color_group(c, &sky, 2));
    assert_eq!(t.list(), "Hero: Hair Skin Line, Sky: Clouds");
}

#[test]
fn a_color_keeps_its_id_in_another_group() {
    let (mut t, [hero, sky], [_, skin, ..]) = Test::new();
    t.act(|c| cmd::move_color(c, &skin, &sky, 0));
    assert_eq!(t.list(), "Hero: Line Hair, Sky: Skin Clouds");
    let colors = &t.e.scene().colors;
    assert_eq!(cmd::group_of(colors, &hero, &skin).unwrap().0, &sky);
    // One step moves it back.
    t.e.undo();
    assert_eq!(t.list(), "Hero: Line Skin Hair, Sky: Clouds");
}

#[test]
fn copies_have_ids_and_names_of_their_own() {
    let (mut t, [hero, _], [line, ..]) = Test::new();
    t.act(|c| cmd::copy_color(c, &line, &Id::new("k")));
    t.act(|c| cmd::copy_color(c, &line, &Id::new("k")));
    assert_eq!(t.list(), "Hero: Line Line copy 1 Line copy Skin Hair, Sky: Clouds");
    let night = Id::new("cm");
    t.act(|c| cmd::copy_color_group(c, &hero, &night));
    assert!(t.list().contains("Hair, Hero copy: Line Line copy 1 Line copy Skin Hair, Sky: Clouds"), "{}", t.list());
    let colors = &t.e.scene().colors;
    assert!(colors[&night].colors.keys().all(|id| !colors[&hero].colors.contains_key(id)));
    t.act(|c| cmd::add_color(c, &night, &Id::new("k"), None, RED));
    assert!(t.list().contains("Hair Color 1, Sky"), "{}", t.list());
}

#[test]
fn the_first_color_brings_its_group() {
    let mut t = Test { e: Editor::new(Scene::new("Shot", 48)) };
    t.act(|c| cmd::add_color(c, &Id::new("cm"), &Id::new("k"), None, RED));
    assert_eq!(t.list(), "Colors: Color 1");
    t.act(|c| Ok(cmd::add_color_group(c, &Id::new("cm"), &cmd::free_group_name(c))));
    assert_eq!(t.list(), "Colors: Color 1, Group 1: ");
    t.e.undo();
    t.e.undo();
    assert_eq!(t.list(), "");
}

#[test]
fn every_change_can_be_undone() {
    let (mut t, [hero, _], [line, skin, ..]) = Test::new();
    let start = t.e.scene().colors.clone();
    let steps = t.e.history().0.len();
    let drag = Id::new("step");
    for n in 1..5 {
        let change = cmd::set_color(&t.e.scene().colors, &skin, [n as f32, 0.0, 0.0, 1.0]).unwrap();
        t.e.apply(change.merged(&drag)).unwrap();
    }
    assert_eq!(cmd::group_of(&t.e.scene().colors, &hero, &skin).unwrap().1.rgba[0], 4.0);
    t.act(|c| cmd::rename_color(c, &line, "Ink"));
    t.act(|c| cmd::rename_color_group(c, &hero, "Heroine"));
    t.act(|c| cmd::remove_color(c, &line));
    assert_eq!(t.list(), "Heroine: Skin Hair, Sky: Clouds");
    t.act(|c| cmd::remove_color_group(c, &hero));
    assert_eq!(t.list(), "Sky: Clouds");
    assert_eq!(t.e.history().0.len(), steps + 5);
    for _ in 0..5 {
        t.e.undo();
    }
    assert_eq!(t.e.scene().colors, start);
    assert!(cmd::set_color(&start, &skin, [f32::NAN, 0.0, 0.0, 1.0]).is_err());
    assert!(cmd::remove_color(&start, &Id::new("k")).is_err());
}

#[test]
fn undo_never_brings_back_what_another_scene_changed() {
    let (mut t, ..) = Test::new();
    t.e.apply(Transaction::new("Rename", vec![Edit::Info(Arc::new(SceneInfo { name: "New".into(), ..SceneInfo::clone(&t.e.scene().info) }))])).unwrap();
    // The same colors again change nothing.
    let same = Arc::new(ColorModels::clone(&t.e.scene().colors));
    t.e.set_colors(same);
    assert!(t.e.history().0.len() > 1);
    t.e.set_colors(Arc::default());
    assert_eq!(t.e.history().0, ["Rename"]);
    t.e.undo();
    assert_eq!((t.e.scene().colors.len(), &*t.e.scene().info.name), (0, "Shot"));
}

#[test]
fn uses_are_counted_in_drawings_and_settings() {
    let (mut t, [hero, _], [line, skin, ..]) = Test::new();
    let (change, layer) = cmd::add_drawing_layer(t.e.scene(), &Id::root(), "legs", 0).unwrap();
    t.e.apply(change).unwrap();
    let picked = |color: &Id| Color::Picked { picker: "core.named".into(), version: 1, params: vec![("model".into(), json::Value::id(&hero)), ("color".into(), json::Value::id(color))] };
    for color in [Color::Named { model: hero.clone(), color: line.clone() }, picked(&line), picked(&skin)] {
        let point = StrokePoint { path: PathPoint::default(), width: 1.0 };
        let stroke = Stroke { id: Id::new("s"), color, points: vec![point; 2], pencil: None, brush: vec![], extra: vec![] };
        t.e.apply(cmd::draw_stroke(t.e.scene(), &layer, 0, stroke, false).unwrap()).unwrap();
    }
    let node = Node { params: vec![("tint".into(), picked(&line).write()), ("size".into(), json::Value::float(2.0))], ..Node::new("core.tint") };
    t.e.apply(Transaction::new("Node", vec![Edit::Node(Id::new("n"), Some(Arc::new(node)))])).unwrap();
    let uses = |ids: &[&Id]| cmd::color_uses(t.e.scene(), &ids.iter().map(|id| (*id).clone()).collect());
    assert_eq!((uses(&[&line]), uses(&[&skin]), uses(&[&line, &skin]), uses(&[&hero])), (3, 1, 4, 0));
}
