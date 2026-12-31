//! What something can be connected to, as a list to pick from. It is for places
//! without wires to drag, such as the timeline.

use super::level::{Item, Kind, Level, Options, Port};
use super::{End, Hit, PICTURE, connect, find_ends};
use crate::search::Entry;
use std::collections::HashSet;
use studio_compiler::Registry;
use studio_model::{Id, Scene, Transaction, commands as cmd};

/// An input that something can be connected to.
pub struct Target {
    /// Under a heading with what it would get.
    pub entry: Entry,
    to: Id,
    ends: (End, End),
}

/// The inputs that a node, a drawing or a group can be connected to, in the group
/// it is in. A layer stands for everything on it. Leaves out what is connected
/// already, and whatever the graph would refuse.
pub fn targets(scene: &Scene, registry: &Registry, from: &Id, frame: i32) -> Vec<Target> {
    let Some(group) = cmd::parent(scene, from) else { return vec![] };
    let level = Level::new(scene, registry, &group, frame, Options { collapsed: &HashSet::new(), organize: false, hide_inactive: false });
    let sources: Vec<usize> = cmd::ends(scene, from).iter().filter_map(|id| level.find(id)).collect();
    let Some(first) = sources.first() else { return vec![] };
    let mut out = vec![];
    // The output of the group comes after everything else.
    for to in (1..level.own()).chain([0]) {
        let item = &level.items[to];
        let inputs = item.takes_input.then_some((PICTURE, None)).into_iter().chain(item.inputs.iter().map(|p| (End::of(p), Some(port_name(item, p)))));
        for (input, label) in inputs {
            for (output, heading) in outputs(&level.items[*first]) {
                let fits = |from: &usize| {
                    let has = outputs(&level.items[*from]).iter().any(|o| o.0 == output);
                    has && find_ends(&level, *from, to, false, output, Some(Hit::In(to, input, None))).is_ok()
                };
                let value = input.name.map(|name| (output.name.unwrap_or("image"), name));
                let done = |from: &usize| level.links.iter().any(|l| l.from == *from && l.to == to && l.value == value);
                if sources.iter().all(fits) && !sources.iter().all(done) {
                    let name = name_of(&level, to);
                    let name = label.map_or(name.clone(), |label| format!("{name}: {label}"));
                    out.push(Target { entry: Entry { tag: item.tag, ..Entry::new(heading, &name) }, to: item.id.clone(), ends: (output, input) });
                }
            }
        }
    }
    out
}

/// Connects something to one of its [`targets`].
pub fn connect_to(scene: &Scene, from: &Id, target: &Target) -> Result<Transaction, String> {
    connect(scene, from, &target.to, target.ends).map_err(|e| e.to_string())
}

/// What an item gives, with a name for each.
fn outputs(item: &Item) -> Vec<(End, &'static str)> {
    let picture = item.makes_image.then_some((PICTURE, "Picture"));
    picture.into_iter().chain(item.outputs.iter().map(|p| (End::of(p), p.label))).collect()
}

/// The name of an input. The ones of settings go by the name of the setting.
fn port_name(item: &Item, port: &Port) -> &'static str {
    let setting = || item.settings.as_ref()?.list.iter().find(|s| s.name == port.name).map(|s| s.label);
    if port.label.is_empty() { setting().unwrap_or(port.name) } else { port.label }
}

/// The title of an item. Several with the same one are told apart by their layer,
/// or else by what is connected to them.
fn name_of(level: &Level, index: usize) -> String {
    let item = &level.items[index];
    if level.items.iter().filter(|i| i.title == item.title && i.kind != Kind::Outside).count() < 2 {
        return item.title.clone();
    }
    let input = || item.links.first().map(|l| format!("{} on {}", item.title, level.items[level.links[*l].from].title));
    item.layer.map(|layer| format!("{} ({layer})", item.title)).or_else(input).unwrap_or(item.title.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Editor, Node, Scene};

    struct Test {
        editor: Editor,
        registry: Registry,
    }

    impl Test {
        fn act<T>(&mut self, f: impl FnOnce(&Scene) -> Result<(Transaction, T), cmd::Refused>) -> T {
            let (t, id) = f(self.editor.scene()).unwrap();
            self.editor.apply(t).unwrap();
            id
        }
        fn drawings(&mut self, name: &str) -> Id {
            self.act(|s| cmd::add_drawing_layer(s, &Id::root(), name, 0))
        }
        fn node(&mut self, kind: &str) -> Id {
            self.act(|s| cmd::add_graph_node(s, &Id::root(), Node::new(kind), [0.0; 2]))
        }
        fn names(&self, from: &Id) -> Vec<String> {
            targets(self.editor.scene(), &self.registry, from, 0).into_iter().map(|t| format!("{}/{}", t.entry.group, t.entry.name)).collect()
        }
        fn pick(&mut self, from: &Id, to: &Id, name: &str) {
            let all = targets(self.editor.scene(), &self.registry, from, 0);
            let target = all.iter().find(|t| t.to == *to && t.entry.name.contains(name)).unwrap_or_else(|| panic!("{name}: {:?}", self.names(from)));
            let change = connect_to(self.editor.scene(), from, target).unwrap();
            self.editor.apply(change).unwrap();
            assert!(self.editor.problems().is_empty());
        }
        fn wired(&self, from: &Id, to: &Id, socket: &str) -> bool {
            self.editor.scene().wires.values().any(|w| w.from == *from && w.to == *to && w.socket == socket)
        }
    }

    fn test() -> Test {
        Test { editor: Editor::new(Scene::new("Shot", 48)), registry: Registry::builtin() }
    }

    #[test]
    fn a_drawing_goes_to_a_deformer_and_that_to_a_certain_composite() {
        let mut t = test();
        let layer = t.drawings("a");
        let drawing = t.editor.scene().placed_on(&layer)[0].clone();
        let (curve, other) = (t.node("core.curve"), t.node(cmd::COMPOSITE));
        t.pick(&layer, &curve, "Curve");
        assert!(t.wired(&drawing, &curve, "image"));
        // What it is connected to isn't offered again, and neither is a loop.
        assert!(!t.names(&drawing).iter().any(|n| n.starts_with("Picture/Curve")), "{:?}", t.names(&drawing));
        t.pick(&curve, &other, "Composite");
        assert!(t.wired(&curve, &other, "image"));
        assert!(!t.names(&other).iter().any(|n| n.starts_with("Picture/Curve")), "{:?}", t.names(&other));
    }

    #[test]
    fn every_drawing_on_a_layer_is_connected() {
        let mut t = test();
        let layer = t.drawings("a");
        let first = t.editor.scene().placed_on(&layer)[0].clone();
        t.act(|s| cmd::add_drawing(s, &layer, 10));
        let curve = t.node("core.curve");
        t.pick(&first, &curve, "Curve");
        // The other one is still to do.
        t.pick(&layer, &curve, "Curve");
        assert!(t.editor.scene().placed_on(&layer).iter().all(|d| t.wired(d, &curve, "image")));
        assert!(!t.names(&layer).iter().any(|n| n.starts_with("Picture/Curve")));
    }

    #[test]
    fn values_go_to_the_inputs_that_take_them() {
        let mut t = test();
        t.drawings("a");
        let (number, opacity) = (t.node("core.number"), t.node("core.opacity"));
        assert_eq!(t.names(&number), ["Number/Opacity: Opacity"]);
        t.pick(&number, &opacity, "Opacity");
        assert!(t.names(&number).is_empty());
        assert!(t.names(&Id::root()).is_empty());
    }
}
