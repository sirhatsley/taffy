//! Node group presets: groups of nodes to start from, such as a drawing.
//!
//! A preset is copied when it is used. Changing it later doesn't change the
//! groups that were made from it.

use crate::{Id, Tag};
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
    /// The heading it is under in lists. May be empty.
    pub folder: String,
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

    /// The drawing that the program comes with: strokes in front of a sketch and
    /// fills, flattened so that a drawing acts as one layer, and its pegs. The
    /// other parts get their timing from the Brush node, and the pegs go to the
    /// composite as well.
    pub fn drawing() -> Preset {
        use crate::commands::{COMPOSITE, DRAWING_PEG, PEGS, SKETCH, STROKE};
        let id = |name: &str| Id::parse(&format!("p-{name}")).expect("a valid ID");
        let [stroke, sketch, fill, peg, mix, root] = ["stroke", "sketch", "fill", "peg", "composite", "group"].map(id);
        let part = |kind| Node { drawing: Some(id("art")), ..Node::new(kind) };
        let flat = vec![("flatten".to_string(), Value::Bool(true))];
        let composite = Node { params: flat, ..Node::new(COMPOSITE) };
        let wire = |from: &Id, to: &Id, name: &str, automatic: bool| Wire {
            from: from.clone(),
            to: to.clone(),
            output: name.into(),
            socket: name.into(),
            automatic,
            extra: vec![],
        };
        let pictures = [(&stroke, &mix), (&sketch, &mix), (&fill, &mix), (&mix, &root)].map(|(from, to)| wire(from, to, IMAGE, true));
        let timing = [&sketch, &fill, &peg].map(|to| wire(&stroke, to, TIMING, false));
        let pegs = wire(&peg, &mix, PEGS, false);
        let wires = pictures.into_iter().chain(timing).chain([pegs]).enumerate().map(|(i, w)| (id(&format!("w{}", i + 1)), w)).collect();
        let mut group = Group::new("Drawing");
        group.nodes = [&stroke, &sketch, &fill, &peg, &mix].map(Id::clone).to_vec();
        Preset {
            name: "Drawing".into(),
            folder: String::new(),
            wires,
            nodes: [(stroke, Node { tag: Some(Tag::default()), ..part(STROKE) }), (sketch, part(SKETCH)), (fill, part("core.fill")), (peg, part(DRAWING_PEG)), (mix, composite)].into(),
            groups: [(root.clone(), group)].into(),
            root,
            layers: BTreeMap::new(),
            places: BTreeMap::new(),
            extra: vec![],
        }
    }

    /// The ID of the preset for drawings with a picture from a file.
    pub fn bitmap_id() -> Id {
        Id::parse("preset-bitmap").expect("a valid ID")
    }

    /// A drawing that only has a picture from a file.
    pub fn bitmap() -> Preset {
        let id = |name: &str| Id::parse(&format!("p-{name}")).expect("a valid ID");
        let (bitmap, mut out) = (id("bitmap"), Preset::drawing());
        out.name = "Bitmap".into();
        let part = Node { drawing: Some(id("art")), tag: Some(Tag::default()), ..Node::new(crate::commands::BITMAP) };
        out.nodes.retain(|_, node| node.drawing.is_none());
        out.wires.get_mut(&id("w1")).expect("it goes to the composite").from = bitmap.clone();
        out.nodes.insert(bitmap.clone(), part);
        out.wires.retain(|_, w| out.nodes.contains_key(&w.from));
        let group = out.groups.get_mut(&id("group")).expect("every preset has one");
        group.nodes = vec![bitmap, id("composite")];
        out
    }

    /// A preset that the program comes with. The project's own ones with the same
    /// ID replace these.
    pub fn builtin(id: &Id) -> Option<Preset> {
        let known = [(Preset::drawing_id(), Preset::drawing as fn() -> Preset), (Preset::bitmap_id(), Preset::bitmap)];
        known.into_iter().find(|(name, _)| name == id).map(|(_, make)| make())
    }

    /// Whether this is what one drawing is made of, so that it goes on a layer.
    pub fn is_drawing(&self) -> bool {
        self.layers.is_empty() && self.nodes.values().any(|n| n.drawing.is_some())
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
            folder: String::new(),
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
    /// Connects the pegs of a drawing from before format 8 to its composite.
    fn gather_pegs(&mut self) {
        use crate::commands::{COMPOSITE, DRAWING_PEG, PEGS};
        for group in self.groups.values() {
            let find = |kind: &str| group.nodes.iter().find(|n| self.nodes.get(n).is_some_and(|n| n.kind == kind));
            let Some((peg, composite)) = find(DRAWING_PEG).zip(find(COMPOSITE)) else { continue };
            if !self.wires.values().any(|w| w.output == PEGS && w.from == *peg && w.socket == PEGS) {
                let wire = Wire { from: peg.clone(), to: composite.clone(), output: PEGS.into(), socket: PEGS.into(), automatic: false, extra: vec![] };
                self.wires.insert(Id::new("w"), wire);
            }
        }
    }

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
        let mut preset = Preset {
            name: f.string("name")?,
            folder: f.read_or("folder", String::new(), |v| v.as_str().map(String::from))?,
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
        let kind = |id: &Id| preset.nodes.get(id).map_or("", |n| &*n.kind);
        for wire in preset.wires.values_mut() {
            if crate::commands::is_old_timing(wire, kind(&wire.from), kind(&wire.to)) {
                (wire.output, wire.socket) = (TIMING.into(), TIMING.into());
            }
        }
        preset.gather_pegs();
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
        if !self.folder.is_empty() {
            out.insert(1, ("folder".into(), Value::text(&self.folder)));
        }
        out.extend(self.extra.iter().cloned());
        Value::Object(out)
    }
}
