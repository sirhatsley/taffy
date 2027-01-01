use std::path::{Path, PathBuf};
use studio_compiler::{Compiler, Description, Eval, GpuType, NodeType, Registry, Role};
use studio_model::{Editor, Id, Node, Scene, commands as cmd};
use studio_plugins::{Package, Plugins, Replaces, Version, missing};

/// A folder that is gone after the test.
struct Temp(PathBuf);
impl Temp {
    fn new() -> Temp {
        let dir = std::env::temp_dir().join(format!("studio-plugins-{}", Id::new("t")));
        std::fs::create_dir(&dir).unwrap();
        Temp(dir)
    }
    fn plugin(&self, folder: &str, manifest: &str, shader: &str) -> PathBuf {
        let dir = self.0.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.json"), manifest).unwrap();
        std::fs::write(dir.join("a.wgsl"), shader).unwrap();
        dir
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SHADER: &str = "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return input_image(p, ctx) * params.amount; }";

fn manifest(version: &str, nodes: &str) -> String {
    format!(r#"{{ "format": "taffy.plugin", "api": 1, "id": "acme", "name": "Acme", "version": "{version}", "nodes": [{nodes}] }}"#)
}
fn node(id: &str, version: u32) -> String {
    format!(r#"{{ "id": "{id}", "version": {version}, "label": "Fade", "role": "flatten", "inPlace": true, "shader": "a.wgsl", "settings": [{{ "name": "amount", "label": "Amount", "type": "slider", "default": 1, "min": 0, "max": 1 }}] }}"#)
}
fn number(n: f32) -> studio_model::json::Value {
    studio_model::json::Value::float(n)
}
fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/taffy-examples")
}

#[test]
fn the_examples_are_nodes_like_any_other() {
    let package = Package::read(&examples()).unwrap();
    assert_eq!(package.labels(), ["Scanlines", "Magnifier", "Sunburst"]);
    assert!(package.warnings.is_empty(), "{:?}", package.warnings);
    let mut registry = Registry::builtin();
    package.add_to(&mut registry).unwrap();
    let glass = registry.newest("taffy-examples.magnifier").unwrap();
    assert_eq!((glass.role(), glass.group()), (Role::PerLayer, "Distort"));
    // A place is two numbers for the user, and one point for the shader.
    assert_eq!(glass.settings().iter().map(|s| s.name).collect::<Vec<_>>(), ["middleX", "middleY", "radius", "zoom"]);
    assert_eq!(glass.params(), [("radius", GpuType::Float), ("zoom", GpuType::Float), ("middle", GpuType::Vec2)]);
    assert_eq!(glass.starting([1000.0, 500.0], 0), [("middleX", 500.0), ("middleY", 250.0)]);

    let mut e = Editor::new(Scene::new("Test", 10));
    e.set_catalog(registry.catalog().into());
    let (t, layer) = cmd::add_layer(e.scene(), &Id::root(), "rays").unwrap();
    e.apply(t).unwrap();
    e.apply(cmd::add_node(e.scene(), &layer, Node::new("taffy-examples.sunburst"), 0, 1).unwrap().0).unwrap();
    let mut compiler = Compiler::new(registry);
    let frame = compiler.compile(e.scene(), &Default::default(), 0);
    assert_eq!((frame.problems.len(), frame.layers.len()), (0, 1));

    // Without the plugin, the scene says what it needs, and keeps the node.
    let before = e.scene().clone();
    compiler.set_registry(Registry::builtin());
    let frame = compiler.compile(e.scene(), &Default::default(), 0);
    assert_eq!((frame.problems.len(), frame.layers.len()), (1, 0));
    let needs = missing(e.scene(), compiler.registry());
    assert_eq!(needs, [("taffy-examples".to_string(), ["sunburst".to_string()].into())].into());
    assert!(e.scene().is_same(&before));
}

#[test]
fn mistakes_are_explained() {
    let temp = Temp::new();
    let read = |manifest: &str, shader: &str| Package::read(&temp.plugin("p", manifest, shader)).map(|_| ()).unwrap_err();
    let good = manifest("1.0.0", &node("fade", 1));
    for (from, to, wanted) in [
        ("\"api\": 1", "\"api\": 99", "newer version of Taffy"),
        ("taffy.plugin", "other", "\"format\" must be"),
        ("\"acme\"", "\"core\"", "id: must be lowercase"),
        ("\"acme\"", "\"../x\"", "id: must be lowercase"),
        ("1.0.0", "one", "version: must be like"),
        ("a.wgsl", "../a.wgsl", "in the plugin's folder"),
        ("a.wgsl", "b.wgsl", "b.wgsl is missing"),
        ("flatten", "blend", "nodes: \"fade\": role: must be"),
        ("slider", "knob", "settings: \"amount\": there is no type \"knob\""),
        ("\"default\": 1", "\"default\": 2", "from \"min\" to \"max\""),
        ("\"name\": \"amount\"", "\"name\": \"while\"", "\"while\" can't be used"),
        ("\"flatten\",", "\"flatten\", \"reach\": \"size\",", "no number called \"size\""),
    ] {
        let wrong = read(&good.replace(from, to), SHADER);
        assert!(wrong.contains(wanted), "{to}: {wrong}");
    }
    let wrong = read(&manifest("1.0.0", &[node("fade", 1), node("fade", 1)].join(",")), SHADER);
    assert!(wrong.contains("acme.fade@1 is already registered"), "{wrong}");
    // The names that the compiler makes up aren't shown.
    for (shader, wanted) in [
        (SHADER.replace("params.amount", "params.much"), "much"),
        (SHADER.replace("vec4f { return", "vec4f { let x: u32 = 1.5; return"), "let x"),
        (SHADER.replace("* params.amount", "+ 1u"), "input_image(p, ctx) + 1u"),
        ("fn helper(a: f32) -> f32 { return a + true; } ".to_string() + SHADER, "a + true"),
        ("fn sample() {}".into(), "must be declared as"),
    ] {
        let wrong = read(&good, &shader);
        assert!(wrong.starts_with("acme.fade") && !wrong.contains("studio_") && wrong.contains(wanted), "{wanted}: {wrong}");
    }
    let odd = good.replace("\"flatten\",", "\"flatten\", \"colour\": 1,");
    assert_eq!(Package::read(&temp.plugin("p", &odd, SHADER)).unwrap().warnings, ["acme.fade: \"colour\" means nothing here"]);
}

#[test]
fn a_packed_plugin_is_the_same_plugin() {
    let temp = Temp::new();
    let package = Package::read(&examples()).unwrap();
    let file = temp.0.join("examples.taffyplugin");
    package.pack(&file).unwrap();
    let again = Package::read(&file).unwrap();
    assert_eq!((again.about, again.warnings.len()), (package.about.clone(), 0));
    assert!(package.pack(&file).is_err(), "it would replace a file");
    std::fs::write(temp.0.join("no.zip"), "hello").unwrap();
    assert!(Package::read(&temp.0.join("no.zip")).unwrap_err().contains("isn't a plugin"));

    // In a folder inside the file, as GitHub makes them. What the plugin doesn't name stays out.
    let file = temp.0.join("github.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, text) in [("acme-main/plugin.json", manifest("1.0.0", &node("fade", 1))), ("acme-main/a.wgsl", SHADER.into()), ("../../evil.txt", "x".into()), ("acme-main/setup.exe", "x".into())] {
        zip.start_file(name, options).unwrap();
        std::io::Write::write_all(&mut zip, text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let mut plugins = Plugins::load(Some(temp.0.join("installed")));
    plugins.install(&Package::read(&file).unwrap()).unwrap();
    let mut files: Vec<String> = std::fs::read_dir(temp.0.join("installed/acme")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    files.sort();
    assert_eq!(files, ["a.wgsl", "plugin.json"]);
    assert!(!temp.0.join("evil.txt").exists());
}

#[test]
fn plugins_are_installed_updated_turned_off_and_removed() {
    let temp = Temp::new();
    let dir = temp.0.join("installed");
    let load = || Plugins::load(Some(dir.clone()));
    let read = |version: &str, nodes: &[String]| Package::read(&temp.plugin("p", &manifest(version, &nodes.join(",")), SHADER)).unwrap();
    let has = |p: &Plugins, version: u32| p.registry().get("acme.fade", version).is_some();

    let mut plugins = load();
    let one = read("1.0.0", &[node("fade", 1), node("other", 1)]);
    assert_eq!(plugins.replaces(&one), Replaces::Nothing);
    plugins.install(&one).unwrap();
    assert!(has(&plugins, 1) && has(&load(), 1));

    plugins.set_on("acme", false).unwrap();
    assert!(!has(&plugins, 1) && !has(&load(), 1));

    // An update turns it on. It says which nodes would go, and lists only offer the newest.
    let two = read("2.0.0", &[node("fade", 1), node("fade", 2)]);
    assert_eq!(plugins.replaces(&two), Replaces::Installed { version: Version::parse("1.0.0"), gone: vec!["acme.other (version 1)".into()] });
    plugins.install(&two).unwrap();
    let registry = load().registry();
    assert!(registry.get("acme.fade", 1).is_some() && registry.get("acme.other", 1).is_none());
    assert_eq!(registry.newest("acme.fade").unwrap().version(), 2);
    assert_eq!(registry.newest_types().filter(|t| t.id() == "acme.fade").count(), 1);

    // A damaged one doesn't get in the way of anything, and can be replaced.
    std::fs::write(dir.join("acme/a.wgsl"), "nonsense").unwrap();
    let mut plugins = load();
    assert!(plugins.get("acme").unwrap().problem.is_some() && !has(&plugins, 1));
    plugins.install(&two).unwrap();
    assert!(plugins.get("acme").unwrap().problem.is_none() && has(&plugins, 2));

    // Stopped just before the new version took the place of the old one.
    std::fs::rename(dir.join("acme"), dir.join(".old-acme")).unwrap();
    assert!(has(&load(), 2));

    plugins.remove("acme").unwrap();
    assert!(!dir.join("acme").exists() && load().all().is_empty());
}

#[test]
fn a_linked_folder_is_read_again_and_mistakes_keep_the_last_good_one() {
    let temp = Temp::new();
    let folder = temp.plugin("mine", &manifest("1.0.0", &node("fade", 1)), SHADER);
    let dir = temp.0.join("installed");
    let mut plugins = Plugins::load(Some(dir.clone()));
    plugins.link(&folder).unwrap();
    assert!(plugins.refresh().is_empty());
    let kernel = |p: &Plugins| p.registry().get("acme.fade", 1).unwrap().code().to_string();

    let brighter = SHADER.replace("params.amount", "(params.amount + 1.0)");
    std::fs::write(folder.join("a.wgsl"), &brighter).unwrap();
    assert_eq!(plugins.refresh(), ["acme"]);
    assert_eq!(kernel(&plugins), brighter);

    std::fs::write(folder.join("a.wgsl"), "fn sample(").unwrap();
    assert_eq!(plugins.refresh(), ["acme"]);
    assert!(plugins.get("acme").unwrap().problem.is_some());
    assert_eq!(kernel(&plugins), brighter);
    assert!(plugins.refresh().is_empty());

    std::fs::write(folder.join("a.wgsl"), SHADER).unwrap();
    assert_eq!(plugins.refresh(), ["acme"]);
    assert!(plugins.get("acme").unwrap().problem.is_none());

    // It is still linked the next time, and removing it leaves the folder alone.
    let package = Package::read(&folder).unwrap();
    let mut plugins = Plugins::load(Some(dir));
    assert!(plugins.get("acme").unwrap().linked.is_some() && plugins.install(&package).is_err());
    plugins.remove("acme").unwrap();
    assert!(folder.join("plugin.json").exists() && plugins.all().is_empty());
}

#[test]
fn a_plugin_only_gets_names_of_its_own() {
    struct Named(&'static str);
    impl NodeType for Named {
        fn describe(&self) -> Description {
            Description::new(self.0, Role::Value)
        }
        fn evaluate(&self, _: &Eval) -> Vec<studio_compiler::GpuValue> {
            vec![]
        }
    }
    let mut registry = Registry::builtin();
    let count = registry.types().count();
    let mut add = |plugin: &str, ids: &[&'static str]| registry.add_plugin(plugin, ids.iter().map(|id| Box::new(Named(id)) as Box<dyn NodeType>).collect());
    assert!(add("core", &["core.mine"]).is_err());
    assert!(add("acme", &["core.blur"]).is_err());
    assert!(add("acme", &["acme-too.x"]).is_err());
    // All of it or nothing.
    assert!(add("acme", &["acme.a", "acme.a"]).is_err());
    add("acme", &["acme.a", "acme.b"]).unwrap();
    assert_eq!(registry.types().count(), count + 2);
}

#[test]
fn an_update_takes_the_nodes_of_old_scenes_along() {
    let temp = Temp::new();
    // The amount was from 0 to 1, and is a percentage now. It has another name too.
    let old = manifest("1.0.0", &node("fade", 1));
    let new = old.replace("\"version\": 1,", r#""version": 2, "upgrades": [{ "from": 1, "steps": [
        { "default": "amount", "value": 1 }, { "scale": "amount", "by": 100 }, { "rename": "amount", "to": "strength" }] }],"#);
    let new = new.replace("1.0.0", "2.0.0").replace("\"name\": \"amount\"", "\"name\": \"strength\"").replace("\"max\": 1", "\"max\": 100");
    let [old, new] = [Package::read(&temp.plugin("a", &old, SHADER)), Package::read(&temp.plugin("b", &new, &SHADER.replace("amount", "strength")))].map(Result::unwrap);
    let mut plugins = Plugins::load(Some(temp.0.join("installed")));
    plugins.install(&old).unwrap();

    let mut e = Editor::new(Scene::new("Test", 10));
    e.set_catalog(plugins.registry().catalog().into());
    let (t, set) = cmd::add_graph_node(e.scene(), &Id::root(), Node { params: vec![("amount".into(), number(0.25))], ..Node::new("acme.fade") }, [0.0; 2]).unwrap();
    e.apply(t).unwrap();
    let (t, unset) = cmd::add_graph_node(e.scene(), &Id::root(), Node::new("acme.fade"), [0.0; 2]).unwrap();
    e.apply(t).unwrap();
    assert!(studio_model::upgrade(e.scene()).is_none());

    // Nothing is lost, so there is nothing to warn about.
    assert_eq!(plugins.replaces(&new), Replaces::Installed { version: Version::parse("1.0.0"), gone: vec![] });
    plugins.install(&new).unwrap();
    e.set_catalog(plugins.registry().catalog().into());
    assert_eq!(missing(e.scene(), &plugins.registry()).len(), 1);
    e.apply(studio_model::upgrade(e.scene()).unwrap()).unwrap();
    assert!(missing(e.scene(), &plugins.registry()).is_empty() && studio_model::upgrade(e.scene()).is_none());
    for (id, strength) in [(set, 25.0), (unset, 100.0)] {
        let node = &e.scene().nodes[&id];
        assert_eq!((node.kind_version, &node.params), (2, &vec![("strength".to_string(), number(strength))]));
    }
}
