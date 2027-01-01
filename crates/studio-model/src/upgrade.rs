//! Turning nodes of an older version of their type into ones of a newer version.
//!
//! A scene never changes to another version by itself while the old one is there. This
//! is for when it isn't, such as after a plugin was updated. The rules are data, so a
//! plugin needs no code for them.

use crate::expression::Expression;
use crate::json::Value;
use crate::{Catalog, Edit, Id, Node, Preset, Scene, Transaction, Wire};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

/// How a node of one older version becomes one of the version that has this. Each older
/// version needs an `Upgrade` of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Upgrade {
    pub from: u32,
    /// These happen in order. Settings that they don't mention stay as they are.
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A setting, an input or an output has another name now. Keyframes and wires go
    /// along.
    Rename { from: Cow<'static, str>, to: Cow<'static, str> },
    /// A number means something else now: it is multiplied, and then added to. This
    /// doesn't reach a number that comes from another node.
    Scale { name: Cow<'static, str>, by: f32, plus: f32 },
    /// What a setting was before if nobody changed it, when that isn't the default any
    /// more, or when the setting is new.
    Default { name: Cow<'static, str>, value: Value },
    /// A setting is gone, with its keyframes.
    Remove { name: Cow<'static, str> },
}

impl Step {
    fn apply(&self, node: &mut Node) {
        match self {
            Step::Rename { from, to } => {
                if node.params.iter().any(|(key, _)| key == from) {
                    node.params.retain(|(key, _)| key != to);
                }
                node.params.iter_mut().filter(|(key, _)| key == from).for_each(|(key, _)| *key = to.to_string());
                if let Some(keys) = node.keys.remove(&**from) {
                    node.keys.insert(to.to_string(), keys);
                }
            }
            Step::Scale { name, by, plus } => {
                for (_, value) in node.params.iter_mut().filter(|(key, _)| key == name) {
                    if let Ok(n) = value.as_float() {
                        *value = Value::float(n * by + plus);
                    }
                }
                for key in node.keys.get_mut(&**name).into_iter().flatten() {
                    key.value = key.value * by + plus;
                    key.handles.iter_mut().for_each(|h| h[1] *= by);
                    key.expression = key.expression.take().map(|e| Expression::new(&format!("({}) * {by} + {plus}", e.text())));
                }
            }
            Step::Default { name, value } => {
                if !node.params.iter().any(|(key, _)| key == name) {
                    node.params.push((name.to_string(), value.clone()));
                }
            }
            Step::Remove { name } => {
                node.params.retain(|(key, _)| key != name);
                node.keys.remove(&**name);
            }
        }
    }
}

/// The nodes and the wires that are different afterwards.
type Changed = (BTreeMap<Id, Node>, BTreeMap<Id, Wire>);

impl Catalog {
    /// The version that a node can be turned into, and how, if its own is missing. The
    /// newest one that knows the way counts.
    fn way(&self, node: &Node) -> Option<(u32, &Upgrade)> {
        self.versions(&node.kind).filter(|(v, _)| *v > node.kind_version).rev().find_map(|(v, info)| Some((v, info.upgrades.iter().find(|u| u.from == node.kind_version)?)))
    }

    fn upgrade<'a>(&self, nodes: impl Iterator<Item = (&'a Id, &'a Node)>, wires: impl Iterator<Item = (&'a Id, &'a Wire)> + Clone) -> Changed {
        let (mut new, mut moved) = (BTreeMap::new(), BTreeMap::<Id, Wire>::new());
        for (id, node) in nodes.filter(|(_, n)| self.of(n).is_none()) {
            let Some((version, upgrade)) = self.way(node) else { continue };
            let mut node = Node { kind_version: version, ..node.clone() };
            for step in &upgrade.steps {
                step.apply(&mut node);
                let Step::Rename { from, to } = step else { continue };
                for (wire_id, wire) in wires.clone().filter(|(_, w)| w.to == *id || w.from == *id) {
                    // Another node at its other end may have changed it already.
                    let now = moved.get(wire_id).unwrap_or(wire);
                    let mut next = now.clone();
                    if now.to == *id && now.socket == *from {
                        next.socket = to.to_string();
                    }
                    if now.from == *id && now.output == *from {
                        next.output = to.to_string();
                    }
                    if next != *now {
                        moved.insert(wire_id.clone(), next);
                    }
                }
            }
            new.insert(id.clone(), node);
        }
        (new, moved)
    }
}

/// Updates the nodes of a scene whose version is missing, where the catalog knows how.
/// `None` if there is nothing to do.
pub fn upgrade(scene: &Scene) -> Option<Transaction> {
    let (nodes, wires) = scene.catalog.upgrade(scene.nodes.iter().map(|(id, n)| (id, &**n)), scene.wires.iter().map(|(id, w)| (id, &**w)));
    let nodes = nodes.into_iter().map(|(id, n)| Edit::Node(id, Some(Arc::new(n))));
    let edits: Vec<Edit> = nodes.chain(wires.into_iter().map(|(id, w)| Edit::Wire(id, Some(Arc::new(w))))).collect();
    (!edits.is_empty()).then(|| Transaction::new("Update nodes", edits))
}

impl Scene {
    /// Gives a scene the node types that are there, and updates nodes that need it. Call
    /// this on a scene that was just read.
    pub fn with_catalog(mut self, catalog: Arc<Catalog>) -> Scene {
        self.catalog = catalog;
        match upgrade(&self) {
            Some(change) => self.with(&change),
            None => self,
        }
    }
}

impl Preset {
    /// The same for what a preset holds.
    pub(crate) fn upgraded(self: Arc<Preset>, catalog: &Catalog) -> Arc<Preset> {
        let (nodes, wires) = catalog.upgrade(self.nodes.iter(), self.wires.iter());
        if nodes.is_empty() {
            return self;
        }
        let mut new = Preset::clone(&self);
        new.nodes.extend(nodes);
        new.wires.extend(wires);
        Arc::new(new)
    }
}
