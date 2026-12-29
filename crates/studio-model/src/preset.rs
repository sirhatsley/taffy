//! Node group presets: groups of nodes to start from, such as a drawing.
//!
//! A preset is copied when it is used. Changing it later doesn't change the
//! groups that were made from it.

use crate::Id;
use crate::json::{self, Fields, Object, Result, Value};
use crate::record::*;
use crate::scene::Scene;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub type Presets = BTreeMap<Id, Arc<Preset>>;

/// A group with everything in it, but without any art. The records are the same
/// as in a scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    /// The group that all of this is in.
    pub root: Id,
    pub nodes: BTreeMap<Id, Node>,
    pub wires: BTreeMap<Id, Wire>,
    pub groups: BTreeMap<Id, Group>,
    /// These have no blocks.
    pub layers: BTreeMap<Id, Layer>,
    /// The node or group that each layer shows.
    pub places: BTreeMap<Id, Id>,
    pub extra: Object,
}

impl Preset {
    /// The ID of the preset for ordinary drawings.
    pub fn drawing_id() -> Id {
        Id::parse("preset-drawing").expect("a valid ID")
    }

    /// The drawing that the program comes with: strokes in front of fills,
    /// flattened so that a drawing acts as one layer.
    pub fn drawing() -> Preset {
        let id = |name: &str| Id::parse(&format!("p-{name}")).expect("a valid ID");
        let (stroke, fill, mix, root) = (id("stroke"), id("fill"), id("composite"), id("group"));
        let part = |kind| Node { drawing: Some(id("art")), ..Node::new(kind) };
        let flat = vec![("flatten".to_string(), Value::Bool(true))];
        let composite = Node { params: flat, ..Node::new(crate::commands::COMPOSITE) };
        let wire = |from: &Id, to: &Id| Wire {
            from: from.clone(),
            to: to.clone(),
            output: IMAGE.into(),
            socket: IMAGE.into(),
            automatic: true,
            extra: vec![],
        };
        let mut group = Group::new("Drawing");
        group.nodes = vec![stroke.clone(), fill.clone(), mix.clone()];
        Preset {
            name: "Drawing".into(),
            wires: [(id("w1"), wire(&stroke, &mix)), (id("w2"), wire(&fill, &mix)), (id("w3"), wire(&mix, &root))].into(),
            nodes: [(stroke, part("core.stroke")), (fill, part("core.fill")), (mix, composite)].into(),
            groups: [(root.clone(), group)].into(),
            root,
            layers: BTreeMap::new(),
            places: BTreeMap::new(),
            extra: vec![],
        }
    }

    /// Whether this is what one drawing is made of, so that it goes on a layer.
    pub fn is_drawing(&self) -> bool {
        let group = self.groups.get(&self.root);
        group.is_some_and(|g| g.rows.is_empty() && g.nodes.iter().any(|n| self.nodes.get(n).is_some_and(|n| n.drawing.is_some())))
    }

    /// Makes a preset of a group, or of the drawing that a layer shows on a
    /// frame, or shows first.
    pub fn of(scene: &Scene, id: &Id, frame: i32, name: &str) -> Option<Preset> {
        let shown = |layer: &Layer, id: &Id| {
            let first = || layer.blocks.iter().filter_map(|b| scene.blocks.get(b)).min_by_key(|b| b.start).map(|b| b.places.clone());
            scene.active_block(id, frame).map(|a| a.block.places.clone()).or_else(first)
        };
        let root = match scene.layers.get(id) {
            Some(layer) => shown(layer, id)?,
            None => id.clone(),
        };
        let mut out = Preset {
            name: name.into(),
            root: root.clone(),
            nodes: BTreeMap::new(),
            wires: BTreeMap::new(),
            groups: BTreeMap::new(),
            layers: BTreeMap::new(),
            places: BTreeMap::new(),
            extra: vec![],
        };
        scene.groups.get(&root)?;
        let mut stack = vec![root.clone()];
        let mut seen = BTreeSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(group) = scene.groups.get(&id) {
                stack.extend(group.rows.iter().chain(&group.nodes).cloned());
                let mut group = Group::clone(group);
                if id == root {
                    (group.position, group.z) = (None, 0);
                }
                out.groups.insert(id, group);
            } else if let Some(layer) = scene.layers.get(&id) {
                if let Some(places) = shown(layer, &id) {
                    stack.push(places.clone());
                    out.places.insert(id.clone(), places);
                }
                out.layers.insert(id, Layer { blocks: vec![], ..Layer::clone(layer) });
            } else if let Some(node) = scene.nodes.get(&id) {
                out.nodes.insert(id, Node::clone(node));
            }
        }
        let inside = |w: &Wire| seen.contains(&w.to) && seen.contains(&w.from) && w.from != root;
        out.wires = scene.wires.iter().filter(|(_, w)| inside(w)).map(|(id, w)| (id.clone(), Wire::clone(w))).collect();
        Some(out)
    }
}

impl Preset {
    /// Whether everything that is mentioned is there. Using a preset relies on it.
    fn check(&self) -> Result<()> {
        let exists = |id: &Id| self.nodes.contains_key(id) || self.groups.contains_key(id) || self.layers.contains_key(id);
        let held = self.groups.values().flat_map(|g| g.rows.iter().chain(&g.nodes));
        let ends = self.wires.values().flat_map(|w| [&w.from, &w.to]);
        match held.chain(ends).chain(self.places.values()).chain([&self.root]).find(|id| !exists(id)) {
            Some(id) => json::err(format!("{id} does not exist")),
            None if !self.groups.contains_key(&self.root) => json::err("the root is not a group"),
            None => Ok(()),
        }
    }
}

impl Record for Preset {
    fn read(value: Value) -> Result<Self> {
        fn table<T: Record>(f: &mut Fields, key: &str) -> Result<BTreeMap<Id, T>> {
            f.read_or(key, BTreeMap::new(), |v| {
                v.into_object()?.into_iter().map(|(id, v)| Ok((Value::text(id).as_id()?, T::read(v)?))).collect()
            })
        }
        let mut f = Fields::new(value)?;
        let preset = Preset {
            name: f.string("name")?,
            root: f.read("root", |v| v.as_id())?,
            nodes: table(&mut f, "nodes")?,
            wires: table(&mut f, "wires")?,
            groups: table(&mut f, "groups")?,
            layers: table(&mut f, "layers")?,
            places: f.read_or("places", BTreeMap::new(), |v| {
                v.into_object()?.into_iter().map(|(id, v)| Ok((Value::text(id).as_id()?, v.as_id()?))).collect()
            })?,
            extra: f.rest(),
        };
        preset.check()?;
        Ok(preset)
    }
    fn write(&self) -> Value {
        fn table<T: Record>(records: &BTreeMap<Id, T>) -> Value {
            Value::Object(records.iter().map(|(id, r)| (id.to_string(), r.write())).collect())
        }
        let places = self.places.iter().map(|(id, p)| (id.to_string(), Value::id(p))).collect();
        let mut out: Object = vec![
            ("name".into(), Value::text(&self.name)),
            ("root".into(), Value::id(&self.root)),
            ("nodes".into(), table(&self.nodes)),
            ("wires".into(), table(&self.wires)),
            ("groups".into(), table(&self.groups)),
            ("layers".into(), table(&self.layers)),
            ("places".into(), Value::Object(places)),
        ];
        out.extend(self.extra.iter().cloned());
        Value::Object(out)
    }
}
