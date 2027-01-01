use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use studio_model::commands as cmd;
use studio_model::json::{self, Value};
use studio_model::*;

/// A folder that is removed when the test ends.
struct Folder(PathBuf);
impl Folder {
    fn new() -> Folder {
        Folder(std::env::temp_dir().join(Id::new("studio-test").as_str()))
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sample() -> (Scene, Id) {
    let mut e = Editor::new(Scene::new("Été \"1\" \\ 🎬\n", 48));
    let (t, layer) = cmd::add_layer(e.scene(), &Id::root(), "legs").unwrap();
    e.apply(t).unwrap();
    for (frame, x) in [(0, 0.1), (1, 1e-7), (2, 16777217.0)] {
        let point = StrokePoint { path: PathPoint { position: [x, -x], ..Default::default() }, width: 1.0 / 3.0 };
        let color = Color::Fixed { space: "linear-srgb".into(), rgba: [12.5, 0.0, 0.0, 1.0] };
        let stroke = Stroke { id: Id::new("s"), color, points: vec![point; 2], pencil: None, brush: vec![], extra: vec![] };
        let t = cmd::draw_stroke(e.scene(), &layer, frame, stroke, true).unwrap();
        e.apply(t).unwrap();
    }
    let (t, _) = cmd::add_graph_node(e.scene(), &Id::root(), Node::new("core.transform"), [0.1, -7.5]).unwrap();
    e.apply(t).unwrap();
    let node = e.scene().nodes.iter().find(|(_, n)| n.kind == "core.transform").unwrap().0.clone();
    for (frame, ease) in [(-3, Ease::Smooth), (4, Ease::Sharp), (9, Ease::Hold)] {
        let t = cmd::add_keys(e.scene(), &node, &[("x", 0.1), ("rotation", 1.0 / 3.0)], frame).unwrap();
        e.apply(t).unwrap();
        let t = cmd::set_ease(e.scene(), &[(node.clone(), frame)], None, ease).unwrap();
        e.apply(t).unwrap();
    }
    let t = cmd::set_tagged(e.scene(), std::slice::from_ref(&node), Some(Tag::Grape)).unwrap();
    e.apply(t).unwrap();
    let t = cmd::set_positions(e.scene(), &[(layer.clone(), [3.0, 1e6])], Some((&Id::root(), [-2.0, 0.3]))).unwrap();
    e.apply(t).unwrap();
    (e.scene().clone(), layer)
}

fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = vec![];
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() { out.extend(files(&path)) } else { out.push((path.clone(), fs::read(&path).unwrap())) }
    }
    out.sort();
    out
}

fn scene_file(dir: &Path, scene: &Scene) -> PathBuf {
    dir.join("scenes").join(scene.info.id.as_str()).join("scene.json")
}
fn cel_file(dir: &Path, scene: &Scene, cel: &Id) -> PathBuf {
    scene_file(dir, scene).with_file_name("cels").join(format!("{cel}.json"))
}

#[test]
fn tags_have_colors_and_older_ones_get_the_first() {
    let read = |tag: &str| {
        let text = format!(r#"{{ "name": "a", "rows": [], "nodes": [] {tag} }}"#);
        Group::read(json::parse(&text).unwrap()).unwrap()
    };
    assert_eq!(read("").tag, None);
    assert_eq!(read(r#", "tagged": true"#).tag, Some(Tag::Strawberry));
    assert_eq!(read(r#", "tagged": true, "tagColor": "blueberry""#).tag, Some(Tag::Blueberry));
    assert_eq!(read(r#", "tagged": true, "tagColor": "from a later version""#).tag, Some(Tag::Strawberry));
    for tag in Tag::ALL.map(Some).into_iter().chain([None]) {
        let group = Group { tag, ..Group::new("a") };
        assert_eq!(Group::read(group.write()).unwrap(), group);
        // Versions without colors still see the tag.
        let Value::Object(fields) = group.write() else { panic!() };
        assert_eq!(fields.iter().any(|(k, v)| k == "tagged" && *v == Value::Bool(true)), tag.is_some());
    }
}

#[test]
fn a_scene_survives_saving_and_loading() {
    let (dir, (scene, _)) = (Folder::new(), sample());
    store::save_scene(&dir.0, &scene, None).unwrap();
    let loaded = store::load_scene(&dir.0, &scene.info.id).unwrap();
    assert_eq!(loaded.problems, []);
    assert_eq!(loaded.value, scene);
    // Saving what was loaded gives identical files, and leaves no temporary ones.
    let before = files(&dir.0);
    let again = Folder::new();
    store::save_scene(&again.0, &loaded.value, None).unwrap();
    let contents = |f: Vec<(PathBuf, Vec<u8>)>| f.into_iter().map(|x| x.1).collect::<Vec<_>>();
    assert_eq!(contents(before), contents(files(&again.0)));
}

#[test]
fn a_project_survives_saving_and_loading() {
    let dir = Folder::new();
    let mut p = Project::new("Film");
    p.frame_rate = [24000, 1001];
    p.scenes.push(Id::new("sc"));
    let skin = NamedColor::new("Skin", [1.5, 0.5, 0.25, 1.0]);
    let mut model = ColorModel { place: 2, ..ColorModel::new("Hero") };
    // Listed in the order that they were added in, whatever their IDs are.
    for id in ["k-z", "k-a", "k-m"] {
        model.add(Id::parse(id).unwrap(), skin.clone());
    }
    p.color_models.insert(Id::new("cm"), model);
    store::save_project(&dir.0, &p).unwrap();
    let loaded = store::load_project(&dir.0).unwrap();
    assert_eq!((&loaded.value, loaded.problems.len()), (&p, 0));
    let model = loaded.value.color_models.values().next().unwrap();
    assert_eq!(model.sorted().iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["k-z", "k-a", "k-m"]);
    for _ in 0..2 {
        store::remove_color_model(&dir.0, p.color_models.keys().next().unwrap()).unwrap();
    }
    assert!(store::load_project(&dir.0).unwrap().value.color_models.is_empty());
}

#[test]
fn unknown_data_and_missing_plugins_are_kept() {
    let (dir, (scene, _)) = (Folder::new(), sample());
    store::save_scene(&dir.0, &scene, None).unwrap();
    let path = scene_file(&dir.0, &scene);
    let node = r#""nodes": { "n-odd": { "type": "acme.swirl", "typeVersion": 9, "params": { "big": 12345678901234567890123, "x": 1.50 }, "future": [null] },"#;
    let text = fs::read_to_string(&path).unwrap().replacen(r#""nodes": {"#, node, 1);
    let text = text.replacen(r#""name""#, r#""notes": { "z": 1, "a": 2 }, "name""#, 1);
    fs::write(&path, text).unwrap();
    let loaded = store::load_scene(&dir.0, &scene.info.id).unwrap();
    assert_eq!(loaded.problems, []);
    store::save_scene(&dir.0, &loaded.value, Some(&loaded.value)).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    for kept in ["acme.swirl", "12345678901234567890123", "1.50", r#""future": [null]"#, r#""notes": { "z": 1, "a": 2 }"#] {
        assert!(text.contains(kept), "lost {kept}");
    }
}

#[test]
fn a_damaged_cel_is_reported_and_never_overwritten() {
    let (dir, (scene, layer)) = (Folder::new(), sample());
    store::save_scene(&dir.0, &scene, None).unwrap();
    let cel = scene.cel_at(&layer, 1).unwrap();
    let path = cel_file(&dir.0, &scene, cel);
    fs::write(&path, "{ half a fi").unwrap();
    let loaded = store::load_scene(&dir.0, &scene.info.id).unwrap();
    assert_eq!(loaded.problems.len(), 1);
    let stroke = scene.cels[cel].art.as_ref().unwrap().strokes[0].clone();
    let refused = cmd::draw_stroke(&loaded.value, &layer, 1, stroke, false);
    assert_eq!(refused, Err(cmd::Refused::MissingArt));
    store::save_scene(&dir.0, &loaded.value, None).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ half a fi");
}

#[test]
fn newer_files_are_refused() {
    let (dir, (scene, _)) = (Folder::new(), sample());
    store::save_scene(&dir.0, &scene, None).unwrap();
    let path = scene_file(&dir.0, &scene);
    let text = fs::read_to_string(&path).unwrap().replacen(r#""version": 12"#, r#""version": 13"#, 1);
    fs::write(&path, text).unwrap();
    assert!(matches!(store::load_scene(&dir.0, &scene.info.id), Err(store::Error::TooNew(_, 13))));
}

#[test]
fn only_changed_cels_are_written() {
    let (dir, (scene, layer)) = (Folder::new(), sample());
    store::save_scene(&dir.0, &scene, None).unwrap();
    let mut next = scene.clone();
    let changed = scene.cel_at(&layer, 0).unwrap();
    let mut cel = Cel::clone(&scene.cels[changed]);
    cel.art.as_mut().unwrap().strokes.clear();
    Arc::make_mut(&mut next.cels).insert(changed.clone(), Arc::new(cel));
    // Mark every file, then see which marks are gone.
    for cel in scene.cels.keys() {
        fs::write(cel_file(&dir.0, &scene, cel), "mark").unwrap();
    }
    store::save_scene(&dir.0, &next, Some(&scene)).unwrap();
    for cel in scene.cels.keys() {
        let marked = fs::read_to_string(cel_file(&dir.0, &scene, cel)).unwrap() == "mark";
        assert_eq!(marked, cel != changed);
    }
}

#[test]
fn ids_cannot_escape_the_project_folder() {
    for bad in ["", "../x-y", "a/b-c", "a\\b-c", "A-b", "con", "-a", "a-", "c:-x", "é-a", "a-b.json"] {
        assert!(Id::parse(bad).is_none(), "{bad}");
    }
    assert!(Id::parse("c-1").is_some());
    let many: std::collections::HashSet<Id> = (0..100_000).map(|_| Id::new("c")).collect();
    assert_eq!(many.len(), 100_000);
}

#[test]
fn json_accepts_valid_text_only() {
    let good = r#" { "a" : [ 1 , -0.5e+3 , true , null , "\u00e9\ud83c\udfac\n\/" ] , "b" : { } } "#;
    let value = json::parse(good).unwrap();
    assert_eq!(json::parse(&json::write(&value)).unwrap(), value);
    let Value::Object(o) = &value else { panic!() };
    assert_eq!(o[0].1.as_array().unwrap()[4], Value::text("é🎬\n/"));

    let deep = "[".repeat(100_000);
    let bad = [
        "", "{", "[1,]", "{\"a\":1,}", "01", "1.", ".5", "+1", "1e", "--1", "nul", "\"\\x\"", "\"\\ud800\"",
        "\"\\ud800\\u0041\"", "\"a\nb\"", "\"open", "[1] 2", "{a:1}", "{\"a\":1,\"a\":2}", "NaN", "\"\\", "\"\\u12é\"", "\"\\é\"", &deep,
    ];
    for text in bad {
        assert!(json::parse(text).is_err(), "accepted {}", &text[..text.len().min(20)]);
    }
}

#[test]
fn scenes_from_before_composites_get_them() {
    let (dir, (scene, layer)) = (Folder::new(), sample());
    store::save_scene(&dir.0, &scene, None).unwrap();
    let path = scene_file(&dir.0, &scene);
    // What the first format looked like: two layers, one with two parts.
    let old = r#"{
      "format": "studio.scene", "version": 1, "id": "ID", "name": "Old", "settings": { "length": 9 },
      "nodes": {
        "n-s": { "type": "core.stroke", "typeVersion": 1, "drawing": "d-1", "params": {} },
        "n-f": { "type": "core.fill", "typeVersion": 1, "drawing": "d-1", "params": {} },
        "n-2": { "type": "two", "typeVersion": 1, "params": {} }, "n-3": { "type": "three", "typeVersion": 1, "params": {} },
        "n-4": { "type": "four", "typeVersion": 1, "params": {} }
      },
      "wires": {
        "w-1": { "from": "l-1", "to": "root", "socket": "image", "automatic": true },
        "w-2": { "from": "l-2", "to": "root", "socket": "image", "automatic": false },
        "w-3": { "from": "l-3", "to": "l-2", "socket": "image", "automatic": false },
        "w-4": { "from": "l-4", "to": "l-2", "socket": "image", "automatic": false }
      },
      "groups": {
        "root": { "name": "Old", "rows": ["l-1", "l-2", "l-3", "l-4"], "nodes": [], "output": "passThrough", "outputPosition": [9, 8] },
        "g-1": { "name": "one-1", "rows": [], "nodes": ["n-s", "n-f"], "output": "flattened" }
      },
      "layers": { "l-1": { "name": "one", "blocks": ["b-1"] }, "l-2": { "name": "two", "blocks": ["b-2"], "position": [3, 4] }, "l-3": { "name": "three", "blocks": ["b-3"] }, "l-4": { "name": "four", "blocks": ["b-4"] } },
      "blocks": { "b-1": { "places": "g-1", "start": 0, "contentLength": 1, "visibleLength": 1, "loop": false, "cels": [] },
        "b-2": { "places": "n-2", "start": 0, "contentLength": 1, "visibleLength": 1 }, "b-3": { "places": "n-3", "start": 0, "contentLength": 1, "visibleLength": 1 },
        "b-4": { "places": "n-4", "start": 0, "contentLength": 1, "visibleLength": 1 } },
      "drawings": { "d-1": { "cels": [] } }, "cels": {}
    }"#;
    fs::write(&path, old.replace("ID", scene.info.id.as_str())).unwrap();
    let loaded = store::load_scene(&dir.0, &scene.info.id).unwrap();
    assert_eq!(loaded.problems, []);
    let new = loaded.value;
    let id = |s: &str| Id::parse(s).unwrap();
    let (outer, inner) = (cmd::composite(&new, &Id::root()).unwrap(), cmd::composite(&new, &id("g-1")).unwrap());
    let inputs = |to: &Id| new.wires.values().filter(|w| w.to == *to).map(|w| w.from.clone()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(inputs(&outer), [id("g-1"), id("n-2")].into());
    assert_eq!(inputs(&inner), [id("n-s"), id("n-f")].into());
    assert_eq!((inputs(&Id::root()), inputs(&id("g-1"))), ([outer.clone()].into(), [inner.clone()].into()));
    assert_eq!((new.nodes[&outer].params.len(), new.nodes[&inner].params.len()), (0, 1));
    assert_eq!(new.nodes[&outer].position, Some([9.0, 8.0]));
    // The layer with two inputs gets a composite of its own.
    let [between] = inputs(&id("n-2")).into_iter().collect::<Vec<_>>().try_into().unwrap();
    assert!(cmd::is_composite(&new, &between) && inputs(&between) == [id("n-3"), id("n-4")].into());
    assert_eq!((new.nodes[&id("n-2")].position, new.layers[&id("l-2")].position), (Some([3.0, 4.0]), None));
    // It is only done once.
    store::save_scene(&dir.0, &new, None).unwrap();
    assert_eq!(store::load_scene(&dir.0, &scene.info.id).unwrap().value, new);
    assert!(!fs::read_to_string(&path).unwrap().contains("passThrough") && scene.layers.contains_key(&layer));
}

#[test]
fn wires_of_a_layer_go_to_everything_on_it() {
    let (dir, (scene, _)) = (Folder::new(), sample());
    store::save_scene(&dir.0, &scene, None).unwrap();
    // Format 5: a layer with two drawings, another one that shares the first of
    // them, and one with two effects. An empty layer lets the first one through.
    let part = |n: u32| format!(r#""n-{n}": {{ "type": "core.stroke", "typeVersion": 1, "drawing": "d-1", "params": {{}} }}"#);
    let group = |n: u32| format!(r#""g-{n}": {{ "name": "arm-{n}", "rows": [], "nodes": ["n-{n}"] }}"#);
    let block = |b: &str, places: &str, start: u32| format!(r#""{b}": {{ "places": "{places}", "start": {start}, "contentLength": 2, "visibleLength": 2 }}"#);
    let old = format!(r#"{{
      "format": "studio.scene", "version": 5, "id": "ID", "name": "Old", "settings": {{ "length": 9 }},
      "nodes": {{ {}, {}, "n-5": {{ "type": "one", "typeVersion": 1, "params": {{}} }}, "n-6": {{ "type": "two", "typeVersion": 1, "params": {{}} }},
        "n-c": {{ "type": "core.composite", "typeVersion": 1, "params": {{}} }} }},
      "wires": {{
        "w-1": {{ "from": "l-1", "to": "l-0", "socket": "image", "automatic": false }},
        "w-2": {{ "from": "l-0", "to": "l-3", "socket": "image", "automatic": false }},
        "w-3": {{ "from": "l-3", "to": "n-c", "socket": "image", "automatic": true }},
        "w-4": {{ "from": "l-2", "to": "n-c", "socket": "image", "automatic": true }},
        "w-5": {{ "from": "n-c", "to": "root", "socket": "image", "automatic": true }}
      }},
      "groups": {{ "root": {{ "name": "Old", "rows": ["l-0", "l-1", "l-2", "l-3"], "nodes": ["n-c"] }}, {}, {} }},
      "layers": {{ "l-0": {{ "name": "empty", "blocks": [] }}, "l-1": {{ "name": "arm", "blocks": ["b-2", "b-1"], "position": [1, 2] }},
        "l-2": {{ "name": "copy", "blocks": ["b-3"] }}, "l-3": {{ "name": "effects", "blocks": ["b-4", "b-5"] }} }},
      "blocks": {{ {}, {}, {}, {}, {} }},
      "drawings": {{ "d-1": {{ "cels": [] }} }}, "cels": {{}}
    }}"#, part(1), part(2), group(1), group(2), block("b-1", "g-1", 0), block("b-2", "g-2", 4), block("b-3", "g-1", 0), block("b-4", "n-5", 0), block("b-5", "n-6", 4));
    fs::write(scene_file(&dir.0, &scene), old.replace("ID", scene.info.id.as_str())).unwrap();
    let loaded = store::load_scene(&dir.0, &scene.info.id).unwrap();
    assert_eq!(loaded.problems, []);
    let new = loaded.value;
    let id = |s: &str| Id::parse(s).unwrap();
    let inputs = |to: &str| new.wires.values().filter(|w| w.to == id(to)).map(|w| w.from.clone()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!((inputs("n-5"), inputs("n-6")), ([id("g-1"), id("g-2")].into(), [id("g-1"), id("g-2")].into()));
    assert!(new.nodes[&id("n-1")].tag == Some(Tag::Strawberry) && new.nodes[&id("n-5")].tag.is_none(), "a drawing starts with its strokes");
    let copy = new.blocks[&id("b-3")].places.clone();
    assert!(copy != id("g-1") && new.drawing_of(&copy) == Some(&id("d-1")), "it has nodes of its own, and shares the drawings");
    assert_eq!(inputs("n-c"), [id("n-5"), id("n-6"), copy].into());
    assert_eq!((new.groups[&id("g-1")].position, new.groups[&id("g-2")].position), (Some([1.0, 2.0]), None));
}

#[test]
fn the_rates_of_a_scene_become_a_hold() {
    let (dir, (scene, _)) = (Folder::new(), sample());
    let id = &scene.info.id;
    store::save_scene(&dir.0, &scene, None).unwrap();
    let path = scene_file(&dir.0, &scene);
    let text = fs::read_to_string(&path).unwrap();
    let old = |rates: &str| {
        let text = text.replacen(r#""version": 12"#, r#""version": 11"#, 1).replacen(r#""length": "#, &format!(r#""rates": {rates}, "length": "#), 1);
        fs::write(&path, text).unwrap();
        let loaded = store::load_scene(&dir.0, id).unwrap();
        assert_eq!(loaded.problems, []);
        assert!(loaded.value.info.settings.iter().all(|s| s.0 != "rates"));
        loaded.value
    };
    let new = old("[[2, 2], [24, 3], [30, 1]]");
    let (hold, node) = new.nodes.iter().find(|(_, n)| n.kind == studio_model::commands::HOLD).unwrap();
    let keys: Vec<_> = node.keys["frames"].iter().map(|k| (k.frame, k.value, k.ease)).collect();
    assert_eq!(keys, [(2, 2.0, Ease::Hold), (24, 3.0, Ease::Hold), (30, 1.0, Ease::Hold)]);
    let last: Vec<_> = new.wires.values().filter(|w| w.to == Id::root()).map(|w| &w.from).collect();
    assert_eq!(last, [hold]);
    let before: Vec<_> = scene.wires.values().filter(|w| w.to == Id::root()).map(|w| &w.from).collect();
    assert_eq!(new.wires.values().filter(|w| w.to == *hold).map(|w| &w.from).collect::<Vec<_>>(), before);
    // Saved again, it stays as it is.
    store::save_scene(&dir.0, &new, None).unwrap();
    assert_eq!(store::load_scene(&dir.0, id).unwrap().value.nodes, new.nodes);
    // Ones all the way need no node.
    assert_eq!(old("[[0, 1]]").nodes.len(), scene.nodes.len());
}
