//! Making things from node group presets, and pegs.

use super::{Builder, DRAWING_PEG, PEGS, Refused, Result, get};
use crate::edit::{Edit, Transaction};
use crate::json::Value;
use crate::record::*;
use crate::scene::Scene;
use crate::{Id, Preset};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The type of the node that makes a layer follow a peg.
pub const FOLLOW_PEG: &str = "core.followPeg";

/// The preset that drawings are made from. The project can replace the usual one.
pub fn drawing_preset(scene: &Scene, id: Option<&Id>) -> Arc<Preset> {
    let find = |id: &Id| scene.presets.get(id).cloned().or_else(|| Preset::builtin(id).map(Arc::new)).filter(|p| p.is_drawing());
    id.and_then(find).or_else(|| find(&Preset::drawing_id())).unwrap_or_else(|| Arc::new(Preset::drawing()))
}

/// Adds what a preset holds: a layer with a drawing, or a group. Returns the row.
pub fn add_preset(scene: &Scene, parent: &Id, id: &Id, name: &str, frame: i32) -> Result<(Transaction, Id)> {
    let preset = scene.presets.get(id).cloned().or_else(|| Preset::builtin(id).map(Arc::new)).ok_or_else(|| Refused::NotFound(id.clone()))?;
    if preset.is_drawing() {
        let own = Some(id).filter(|id| **id != Preset::drawing_id());
        return super::add_preset_layer(scene, parent, name, frame, own);
    }
    let mut b = Builder::new(scene);
    let group = b.use_preset(&preset, name, frame)?;
    b.add_row(parent, &group)?;
    Ok((b.done("Add preset"), group))
}

/// Changes what new drawings on a layer are made from.
pub fn set_preset(scene: &Scene, layer: &Id, preset: Option<Id>) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let record = Layer { preset, ..get(&scene.layers, layer)? };
    b.push(Edit::Layer(layer.clone(), Some(Arc::new(record))));
    Ok(b.done("Use preset"))
}

/// The value that a node saves to say which peg it uses. Without a name, it is
/// the first one on that layer.
pub fn peg_reference(layer: &Id, peg: &str) -> Value {
    Value::Object(vec![("layer".into(), Value::id(layer)), ("peg".into(), Value::text(peg))])
}

/// The layer and the name of a peg that a node uses.
pub fn read_peg_reference(value: &Value) -> Option<(Id, String)> {
    let Value::Object(fields) = value else { return None };
    let find = |key: &str| fields.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    Some((find("layer")?.as_id().ok()?, find("peg")?.as_str().ok()?.to_string()))
}

impl Builder {
    /// Connects the pegs of a layer to every setting that uses one of them, and
    /// nothing else. So the wires always say what the settings do, whichever of
    /// the two was changed, and also after copying or deleting something.
    pub(super) fn send_pegs(&mut self) {
        let scene = &self.scene;
        let have: BTreeMap<(&Id, &Id, &str), &Id> = scene.wires.iter().filter(|(_, w)| w.output == PEGS).map(|(id, w)| ((&w.from, &w.to, &*w.socket), id)).collect();
        let uses = scene.nodes.iter().flat_map(|(id, n)| n.params.iter().filter_map(move |(key, v)| Some((id, &**key, read_peg_reference(v)?.0))));
        let mut uses = uses.peekable();
        if have.is_empty() && uses.peek().is_none() {
            return;
        }
        // Deleting a block keeps its nodes, but they aren't part of anything.
        let here: BTreeSet<&Id> = scene.groups.values().flat_map(|g| &g.nodes).chain(scene.blocks.values().map(|b| &b.places)).collect();
        let mut wanted: BTreeSet<(&Id, &Id, &str)> = BTreeSet::new();
        for (to, socket, layer) in uses.filter(|u| here.contains(u.0)) {
            if scene.wires.values().any(|w| w.to == *to && w.socket == socket && w.output != PEGS) {
                continue;
            }
            let drawings = scene.placed_on(&layer).into_iter().filter_map(|g| scene.groups.get(g));
            let pegs = drawings.flat_map(|g| &g.nodes).filter(|n| scene.nodes.get(n).is_some_and(|n| n.kind == DRAWING_PEG));
            wanted.extend(pegs.map(|from| (from, to, socket)));
        }
        let old: Vec<Id> = have.iter().filter(|(ends, _)| !wanted.contains(*ends)).map(|(_, id)| (*id).clone()).collect();
        let new: Vec<(Id, Id, String)> = wanted.into_iter().filter(|ends| !have.contains_key(ends)).map(|(from, to, socket)| (from.clone(), to.clone(), socket.to_string())).collect();
        old.into_iter().for_each(|id| self.push(Edit::Wire(id, None)));
        for (from, to, socket) in new {
            if !super::feeds(&self.scene, &to, &from) {
                self.wire_output(&from, PEGS, &to, &socket, false);
            }
        }
    }

    /// Makes a setting use a peg of a layer: one with the same name as before, or
    /// else the first.
    pub(super) fn use_pegs_of(&mut self, layer: &Id, node: &Id, setting: &str) -> Result<()> {
        let names = pegs_on(&self.scene, layer);
        let old = get(&self.scene.nodes, node)?.params.iter().find(|(key, _)| key == setting).and_then(|(_, v)| read_peg_reference(v));
        let name = old.map(|o| o.1).filter(|n| names.contains(n)).or(names.first().cloned()).unwrap_or_default();
        self.edit_node(node, |n| {
            n.params.retain(|(key, _)| key != setting);
            n.params.push((setting.into(), peg_reference(layer, &name)));
        })
    }
}

/// Makes something follow a peg, by putting a node right after it. `node` is an
/// effect with a setting called `setting` for the peg. A layer stands for
/// everything on it. Returns the new node.
pub fn follow_peg(scene: &Scene, item: &Id, mut node: Node, setting: &str, peg: Value) -> Result<(Transaction, Id)> {
    let home = super::parent(scene, item).ok_or(Refused::NotHere)?;
    let from = super::ends(scene, item);
    let to = scene.wires.values().find(|w| w.is_image() && from.contains(&w.from)).map(|w| w.to.clone());
    let mut b = Builder::new(scene);
    let id = Id::new("n");
    node.params.retain(|(key, _)| key != setting);
    node.params.push((setting.into(), peg));
    b.push(Edit::Node(id.clone(), Some(Arc::new(node))));
    b.edit_group(&home, |g| g.nodes.push(id.clone()))?;
    let t = b.done("Follow peg");
    let t = match to {
        Some(to) => t.then(scene, |s| super::insert(s, &id, item, &to))?,
        None => t.then(scene, |s| Ok(super::connect(s, item, &id, IMAGE)))?,
    };
    Ok((Transaction { label: "Follow peg".into(), ..t }, id))
}

/// Every cel that the blocks on a layer can show.
fn cels_on(scene: &Scene, layer: &Id) -> Vec<Id> {
    let blocks = scene.layers.get(layer).into_iter().flat_map(|l| &l.blocks).filter_map(|b| scene.blocks.get(b));
    let drawings = blocks.filter_map(|b| scene.drawings.get(scene.drawing_of(&b.places)?));
    let mut cels: Vec<Id> = drawings.flat_map(|d| d.cels.iter().cloned()).collect();
    cels.sort();
    cels.dedup();
    cels
}

/// The names of the pegs on a layer's drawings.
pub fn pegs_on(scene: &Scene, layer: &Id) -> Vec<String> {
    let cels = cels_on(scene, layer).into_iter().filter_map(|c| scene.cels.get(&c)?.art.as_ref());
    let mut names: Vec<String> = cels.flat_map(|a| a.pegs.iter().map(|p| p.name.clone())).collect();
    names.sort();
    names.dedup();
    names
}

/// Renames a peg on all of a layer's drawings, and in the nodes that use it.
pub fn rename_peg(scene: &Scene, layer: &Id, from: &str, to: &str) -> Result<Transaction> {
    let to = to.trim();
    if to.is_empty() || from != to && pegs_on(scene, layer).iter().any(|p| p == to) {
        return Err(Refused::BadPegName);
    }
    let mut b = Builder::new(scene);
    for cel in cels_on(scene, layer) {
        let has = |art: &Art| art.pegs.iter().any(|p| p.name == from);
        if scene.cels.get(&cel).and_then(|c| c.art.as_ref()).is_some_and(has) {
            b.change_art(&cel, |art| art.pegs.iter_mut().filter(|p| p.name == from).for_each(|p| p.name = to.into()))?;
        }
    }
    let old = peg_reference(layer, from);
    for (id, node) in scene.nodes.iter().filter(|(_, n)| n.params.iter().any(|(_, v)| *v == old)) {
        let mut node = Node::clone(node);
        node.params.iter_mut().filter(|(_, v)| *v == old).for_each(|(_, v)| *v = peg_reference(layer, to));
        b.push(Edit::Node(id.clone(), Some(Arc::new(node))));
    }
    Ok(b.done("Rename peg"))
}

impl Builder {
    /// Copies a preset into the scene, with a new empty drawing for each one in
    /// it. Returns the group, which isn't part of anything yet.
    pub(super) fn use_preset(&mut self, preset: &Preset, name: &str, frame: i32) -> Result<Id> {
        let mut names: BTreeMap<Id, Id> = BTreeMap::new();
        names.extend(preset.nodes.keys().map(|id| (id.clone(), Id::new("n"))));
        names.extend(preset.groups.keys().map(|id| (id.clone(), Id::new("g"))));
        names.extend(preset.layers.keys().map(|id| (id.clone(), Id::new("l"))));
        let new = |id: &Id| names.get(id).cloned().ok_or(Refused::NoPreset);
        let mut drawings: BTreeMap<&Id, Id> = BTreeMap::new();
        for (id, node) in &preset.nodes {
            let mut node = node.clone();
            if let Some(old) = &preset.nodes[id].drawing {
                if !drawings.contains_key(old) {
                    let drawing = Id::new("d");
                    self.push(Edit::Drawing(drawing.clone(), Some(Arc::default())));
                    drawings.insert(old, drawing);
                }
                node.drawing = Some(drawings[old].clone());
            }
            self.push(Edit::Node(new(id)?, Some(Arc::new(node))));
        }
        for (id, group) in &preset.groups {
            let mut group = group.clone();
            for inner in group.rows.iter_mut().chain(&mut group.nodes) {
                *inner = new(inner)?;
            }
            if *id == preset.root {
                group.name = name.into();
            }
            self.push(Edit::Group(new(id)?, Some(Arc::new(group))));
        }
        for (id, layer) in &preset.layers {
            self.push(Edit::Layer(new(id)?, Some(Arc::new(Layer { blocks: vec![], ..layer.clone() }))));
        }
        // A drawing that several layers share gets a copy for each.
        let mut used: BTreeMap<&Id, Id> = BTreeMap::new();
        for (layer, places) in &preset.places {
            let mut id = new(places)?;
            if used.values().any(|u| *u == id) {
                id = self.copy_placed(&id, &mut BTreeMap::new())?;
            }
            used.insert(layer, id);
        }
        // Older presets have wires that end at layers.
        let mut ends = names.clone();
        ends.extend(used.iter().map(|(layer, id)| ((*layer).clone(), id.clone())));
        for wire in preset.wires.values() {
            new(&wire.from).and(new(&wire.to))?;
            let empty = |id: &Id| preset.layers.contains_key(id) && !preset.places.contains_key(id);
            if !empty(&wire.from) && !empty(&wire.to) {
                self.rewire(wire, &ends);
            }
        }
        self.rename_ids(&names)?;
        for (layer, places) in used {
            let layer_id = new(layer)?;
            let mut layer = get(&self.scene.layers, &layer_id)?;
            let draws = self.scene.drawing_of(&places).is_some();
            // An effect is there all the time.
            let block = if draws { Block::new(places, frame, 1) } else { Block::new(places, 0, self.scene.info.length.max(1)) };
            let block_id = Id::new("b");
            self.push(Edit::Block(block_id.clone(), Some(Arc::new(block))));
            layer.blocks.push(block_id.clone());
            self.push(Edit::Layer(layer_id, Some(Arc::new(layer))));
            if draws {
                self.add_cel(&block_id, 0)?;
            }
        }
        new(&preset.root)
    }
}
