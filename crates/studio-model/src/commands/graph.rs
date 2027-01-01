//! Changes made in the graph view.
//!
//! A group's graph holds the groups in it, everything that is on its layers, its
//! own nodes, and one output. The layers themselves are only on the timeline, and
//! decide when something is active. Grouping something here nests its layer there.

use super::{Builder, Refused, Result, get};
use crate::edit::{Edit, Transaction};
use crate::json::Value;
use crate::order::{self, ORDER};
use crate::record::*;
use crate::scene::{Scene, SceneInfo};
use crate::{Ease, Id, Key, Tag};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The group that a row or node is directly in. Something on a layer is where
/// that layer is.
pub fn parent(scene: &Scene, id: &Id) -> Option<Id> {
    let id = scene.layer_of(id).unwrap_or(id);
    scene.groups.iter().find(|(_, g)| g.rows.contains(id) || g.nodes.contains(id)).map(|(id, _)| id.clone())
}

/// What the graph of a group shows: the groups and what is on the layers in it,
/// in the order of the timeline, and then its own nodes.
pub fn members<'a>(scene: &'a Scene, group: &Id) -> Vec<&'a Id> {
    let Some(group) = scene.groups.get(group) else { return vec![] };
    let row = |row: &'a Id| if scene.layers.contains_key(row) { scene.placed_on(row) } else { vec![row] };
    group.rows.iter().flat_map(row).chain(&group.nodes).collect()
}

/// Whether a group is part of the timeline, rather than placed by a block.
pub fn holds_rows(scene: &Scene, id: &Id) -> bool {
    let mut at = id;
    for _ in 0..=scene.groups.len() {
        if *at == Id::root() {
            return true;
        }
        match scene.groups.iter().find(|(_, g)| g.rows.contains(at)) {
            Some((up, _)) => at = up,
            None => return false,
        }
    }
    false
}

pub fn is_composite(scene: &Scene, id: &Id) -> bool {
    scene.nodes.get(id).is_some_and(|n| n.kind == super::COMPOSITE)
}

/// Whether an input can have several wires. Any other input has one, whatever
/// kind of value it takes.
pub fn takes_several(scene: &Scene, id: &Id) -> bool {
    is_composite(scene, id)
}

/// Whether the image of one thing reaches another, or they are the same.
pub fn feeds(scene: &Scene, from: &Id, to: &Id) -> bool {
    let (mut seen, mut stack) = (BTreeSet::new(), vec![from]);
    while let Some(id) = stack.pop() {
        if id == to {
            return true;
        }
        if seen.insert(id) {
            stack.extend(scene.wires.values().filter(|w| w.from == *id).map(|w| &w.to));
        }
    }
    false
}

/// The composite that gathers what a group shows. It may have effects after it.
pub fn composite(scene: &Scene, group: &Id) -> Option<Id> {
    let own = scene.groups.get(group)?;
    let members: BTreeSet<&Id> = members(scene, group).into_iter().collect();
    let here = |id: &&Id| members.contains(*id);
    let into = |id: &Id| scene.wires.values().filter(|w| w.is_image() && w.to == *id).map(|w| &w.from).filter(here).collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    let mut stack = into(group);
    // If the output was cut, a composite that isn't shown still does its job.
    if stack.is_empty() {
        return own.nodes.iter().find(|n| is_composite(scene, n)).cloned();
    }
    while let Some(id) = stack.pop() {
        if is_composite(scene, id) {
            return Some(id.clone());
        }
        if seen.insert(id) {
            stack.extend(into(id));
        }
    }
    None
}

/// Changes a scene from an older format. In format 1, groups had no composite
/// node: everything went to the group's output, and the parts of a drawing did
/// so without wires. Before format 3, effects accepted several wires. Before
/// format 6, wires ended at layers, and layers could share a drawing. Before format
/// 8, the parts of a drawing got its strokes instead of its timing, and its pegs
/// weren't connected to its composite. Before format 12, the settings of a scene said
/// for how many frames its pictures stay.
pub fn upgrade(scene: &Scene, version: u32) -> Transaction {
    let mut b = Builder::new(scene);
    let groups: Vec<Id> = if version < 2 { scene.groups.keys().cloned().collect() } else { vec![] };
    for id in groups {
        let mut flatten = false;
        let mut old = Group::clone(&b.scene.groups[&id]);
        old.extra.retain(|(key, value)| {
            flatten |= key == "output" && value.as_str() == Ok("flattened");
            key != "output"
        });
        b.push(Edit::Group(id.clone(), Some(Arc::new(old))));
        let Ok(composite) = b.add_composite(&id, flatten) else { continue };
        if !holds_rows(scene, &id) {
            for part in scene.groups[&id].nodes.iter().filter(|n| !scene.wires.values().any(|w| w.from == **n)) {
                b.wire_once(part, &composite, "image", true);
            }
        }
    }
    if version < 3 {
        let mut count: BTreeMap<&Id, usize> = BTreeMap::new();
        scene.wires.values().filter(|w| w.socket == "image").for_each(|w| *count.entry(&w.to).or_default() += 1);
        // Groups got theirs in format 2.
        let several = count.into_iter().filter(|(id, n)| *n > 1 && !takes_several(scene, id) && !scene.groups.contains_key(*id));
        for id in several.map(|(id, _)| id) {
            let Some(home) = parent(scene, id) else { continue };
            let at = scene.nodes.get(id).map(|n| n.position).or(scene.layers.get(id).map(|l| l.position)).flatten();
            let mut node = Node::new(super::COMPOSITE);
            node.position = at.map(|p| [p[0] - STEP, p[1]]);
            let composite = Id::new("n");
            b.push(Edit::Node(composite.clone(), Some(Arc::new(node))));
            if b.edit_group(&home, |g| g.nodes.push(composite.clone())).is_ok() {
                for w in b.unwire(|w| w.to == *id && w.socket == "image") {
                    b.wire_once(&w.from, &composite, "image", w.automatic);
                }
                b.wire(&composite, id, "image", false);
            }
        }
    }
    if version < 6 {
        b.split_layers();
    }
    b.send_timing();
    if version < 8 {
        b.gather_pegs();
        // The strokes stood for a drawing, without saying so.
        for places in scene.layers.keys().flat_map(|l| scene.placed_on(l)).filter(|p| scene.groups.contains_key(*p)) {
            if let Some(main) = b.scene.main_node(places).cloned() {
                let _ = b.edit_node(&main, |n| n.tag = Some(Tag::default()));
            }
        }
    }
    if version < 12 {
        b.hold_rates();
    }
    b.done("Upgrade")
}

/// Puts a Hold right before the output of the scene, so that it holds the whole
/// picture. Each marker has a frame, and for how many frames pictures stay from there.
/// Returns the node.
pub fn hold_all(scene: &Scene, markers: &[(i32, i32)]) -> Result<(Transaction, Id)> {
    if markers.iter().any(|(_, stay)| *stay < 1) {
        return Err(Refused::TooShort);
    }
    let mut b = Builder::new(scene);
    let id = b.hold_all(markers);
    Ok((b.done("Hold pictures"), id))
}

impl Builder {
    fn hold_all(&mut self, markers: &[(i32, i32)]) -> Id {
        let (root, id) = (Id::root(), Id::new("n"));
        let mut node = Node { always_active: Some(true), ..Node::new(super::HOLD) };
        let mut keys: Vec<Key> = markers.iter().map(|(frame, stay)| Key::number(*frame, *stay as f32, Ease::Hold)).collect();
        keys.sort_by_key(|k| k.frame);
        keys.dedup_by_key(|k| k.frame);
        node.keys.insert(super::HOLD_FOR.into(), keys);
        self.push(Edit::Node(id.clone(), Some(Arc::new(node))));
        // Every scene has its outermost group.
        let _ = self.edit_group(&root, |g| g.nodes.push(id.clone()));
        let last = self.unwire(|w| w.to == root && w.is_image());
        // It takes only one picture.
        let from = match &last[..] {
            [] | [_] => last.iter().map(|w| w.from.clone()).collect(),
            several => {
                let both = Id::new("n");
                self.push(Edit::Node(both.clone(), Some(Arc::new(Node::new(super::COMPOSITE)))));
                let _ = self.edit_group(&root, |g| g.nodes.push(both.clone()));
                several.iter().for_each(|w| self.wire_once(&w.from, &both, IMAGE, false));
                vec![both]
            }
        };
        from.iter().for_each(|from: &Id| self.wire_once(from, &id, IMAGE, false));
        self.wire_once(&id, &root, IMAGE, false);
        id
    }

    /// The rates of a scene become a Hold.
    fn hold_rates(&mut self) {
        let mut info = SceneInfo::clone(&self.scene.info);
        let Some(i) = info.settings.iter().position(|(key, _)| key == "rates") else { return };
        let one = |v: &Value| match v.as_array().ok()? {
            [from, stay] => {
                let (from, stay): (i32, i32) = (from.as_int().ok()?, stay.as_int().ok()?);
                Some((from.max(0), stay.clamp(1, 1000)))
            }
            _ => None,
        };
        // What makes no sense is left out.
        let rates: Vec<(i32, i32)> = info.settings.remove(i).1.as_array().map(|all| all.iter().filter_map(one).collect()).unwrap_or_default();
        self.push(Edit::Info(Arc::new(info)));
        if rates.iter().any(|r| r.1 > 1) {
            self.hold_all(&rates);
        }
    }
}

/// Puts an effect right after something, before whatever that went to. So it changes
/// that and nothing else. The effect leaves the place where it was, and what was on
/// either side of it there is connected. A layer stands for everything on it.
pub fn apply(scene: &Scene, effect: &Id, from: &Id) -> Result<Transaction> {
    let from = super::ends(scene, from);
    if from.iter().any(|id| feeds(scene, effect, id)) {
        return Err(Refused::Loop);
    }
    let mut b = Builder::new(scene);
    let mut next = b.lift(effect, &from);
    next.extend(b.unwire(|w| w.is_image() && w.to != *effect && from.contains(&w.from)));
    from.iter().for_each(|id| b.wire_once(id, effect, IMAGE, false));
    for w in next {
        // What else goes there needs a composite, if it can't take several.
        let others = b.wires(|o| o.is_image() && o.to == w.to && o.from != *effect);
        if !others.is_empty() && !takes_several(&b.scene, &w.to) {
            let home = parent(scene, effect).ok_or(Refused::NotHere)?;
            let both = Id::new("n");
            b.push(Edit::Node(both.clone(), Some(Arc::new(Node::new(super::COMPOSITE)))));
            b.edit_group(&home, |g| g.nodes.push(both.clone()))?;
            for (id, other) in others {
                b.push(Edit::Wire(id, Some(Arc::new(Wire { to: both.clone(), ..Wire::clone(&other) }))));
            }
            b.wire(effect, &both, IMAGE, false);
            b.wire(&both, &w.to, IMAGE, false);
        } else {
            b.wire_once(effect, &w.to, IMAGE, w.automatic);
        }
    }
    b.restore_automatic(effect);
    Ok(b.done("Connect"))
}

const OFFSET: f32 = 30.0;
/// How far apart things that follow each other are in the graph.
const STEP: f32 = 214.0;

impl Builder {
    /// Starts the first drawing of something without a block, if it draws.
    pub(super) fn start_free(&mut self, id: &Id, name: &str) -> Result<()> {
        let Some(drawing) = self.scene.drawing_of(id).cloned() else { return Ok(()) };
        let mut record = get(&self.scene.drawings, &drawing)?;
        if record.cels.is_empty() {
            let cel = Id::new("c");
            self.push(Edit::Cel(cel.clone(), Some(Arc::new(Cel::new(&super::next_name(name, std::iter::empty()))))));
            record.cels.push(cel);
            self.push(Edit::Drawing(drawing, Some(Arc::new(record))));
        }
        // It goes back to the graph when its last block is deleted.
        let nodes: Vec<Id> = if self.scene.nodes.contains_key(id) { vec![id.clone()] } else { self.scene.nodes_in(id).into_iter().cloned().collect() };
        for node in nodes.iter().filter(|n| self.scene.nodes[*n].drawing.is_some()).cloned().collect::<Vec<_>>() {
            self.edit_node(&node, |n| n.always_active = Some(true))?;
        }
        Ok(())
    }

    /// Puts an effect after everything else that a group shows, right before its output.
    pub(super) fn put_last(&mut self, id: &Id, home: &Id) -> Result<()> {
        if self.scene.wires.values().any(|w| w.is_image() && (w.from == *id || w.to == *id)) {
            return Ok(());
        }
        let composite = match self.composite(home) {
            Some(id) => id,
            None => self.add_composite(home, false)?,
        };
        let before: Vec<Id> = self.unwire(|w| w.is_image() && w.to == *home).into_iter().map(|w| w.from.clone()).collect();
        // Without anything there, the output was disconnected.
        for from in if before.is_empty() { vec![composite] } else { before } {
            self.wire(&from, id, IMAGE, true);
        }
        self.wire(id, home, IMAGE, true);
        Ok(())
    }

    /// Whether an effect changes the whole group that it is in.
    pub(super) fn is_after_composite(&self, id: &Id) -> bool {
        let composite = parent(&self.scene, id).and_then(|home| self.composite(&home));
        composite.is_some_and(|c| c != *id && feeds(&self.scene, &c, id))
    }

    /// Takes an effect out of the picture, and connects what was on either side of it.
    /// If it changes one of `from` already, or something that shares a layer with one,
    /// it keeps that, and this returns the wires that went on from there.
    pub(super) fn lift(&mut self, id: &Id, from: &[Id]) -> Vec<Arc<Wire>> {
        let outputs = self.unwire(|w| w.is_image() && w.from == *id);
        let scene = self.scene.clone();
        if scene.wires.values().any(|w| w.is_image() && w.to == *id && from.iter().any(|f| w.from == *f || super::beside(&scene, &w.from, f))) {
            return outputs;
        }
        for input in self.unwire(|w| w.is_image() && w.to == *id) {
            outputs.iter().for_each(|o| self.wire_once(&input.from, &o.to, &o.socket, input.automatic && o.automatic));
        }
        vec![]
    }

    /// Hands the wires and the place of each layer to what is on it.
    fn split_layers(&mut self) {
        // An empty layer let everything through.
        for layer in self.scene.clone().layers.keys().filter(|l| self.scene.placed_on(l).is_empty()).cloned().collect::<Vec<_>>() {
            let wires = self.unwire(|w| w.from == layer || w.to == layer);
            for input in wires.iter().filter(|w| w.to == layer && w.is_image()) {
                for output in wires.iter().filter(|w| w.from == layer && w.is_picture()) {
                    self.wire_once(&input.from, &output.to, &output.socket, output.automatic);
                }
            }
        }
        let mut seen = BTreeSet::new();
        for layer in super::layers_in(&self.scene.clone(), &Id::root()) {
            let old = self.scene.clone();
            for places in old.placed_on(&layer) {
                if seen.insert(places.clone()) || !old.groups.contains_key(places) {
                    continue;
                }
                let Ok(copy) = self.copy_placed(places, &mut BTreeMap::new()) else { continue };
                let _ = self.name_after(&copy, &old.layers[&layer].name);
                for b in old.layers[&layer].blocks.iter().filter(|b| old.blocks.get(b).is_some_and(|b| b.places == *places)) {
                    let block = Block { places: copy.clone(), ..Block::clone(&old.blocks[b]) };
                    self.push(Edit::Block(b.clone(), Some(Arc::new(block))));
                }
            }
        }
        let scene = self.scene.clone();
        for (id, wire) in scene.wires.iter().filter(|(_, w)| scene.layers.contains_key(&w.from) || scene.layers.contains_key(&w.to)) {
            self.push(Edit::Wire(id.clone(), None));
            // A value is for one type of node. The rest of the layer ignored it.
            let ends = |id: &Id| {
                let mut all = super::ends(&scene, id);
                if scene.layers.contains_key(id) && !wire.is_picture() {
                    let kind = |id: &Id| scene.nodes.get(id).map(|n| n.kind.clone());
                    let first = all.first().and_then(kind);
                    all.retain(|id| kind(id) == first);
                }
                all
            };
            let mut name = Some(id.clone());
            for from in ends(&wire.from) {
                for to in ends(&wire.to) {
                    let wire = Wire { from: from.clone(), to, ..Wire::clone(wire) };
                    self.push(Edit::Wire(name.take().unwrap_or_else(|| Id::new("w")), Some(Arc::new(wire))));
                }
            }
        }
        for (id, layer) in scene.layers.iter().filter(|(_, l)| l.position.is_some()) {
            // The others get a free place beside it.
            if let Some(first) = scene.placed_on(id).first() {
                let _ = self.set_position(first, layer.position);
            }
            let _ = self.set_position(id, None);
        }
    }

    pub(super) fn edit_group(&mut self, id: &Id, change: impl FnOnce(&mut Group)) -> Result<()> {
        let mut group = get(&self.scene.groups, id)?;
        change(&mut group);
        self.push(Edit::Group(id.clone(), Some(Arc::new(group))));
        Ok(())
    }

    fn wires(&self, which: impl Fn(&Wire) -> bool) -> Vec<(Id, Arc<Wire>)> {
        self.scene.wires.iter().filter(|(_, w)| which(w)).map(|(id, w)| (id.clone(), w.clone())).collect()
    }

    pub(super) fn unwire(&mut self, which: impl Fn(&Wire) -> bool) -> Vec<Arc<Wire>> {
        let wires = self.wires(which);
        wires.iter().for_each(|(id, _)| self.push(Edit::Wire(id.clone(), None)));
        wires.into_iter().map(|w| w.1).collect()
    }

    pub(super) fn composite(&self, group: &Id) -> Option<Id> {
        composite(&self.scene, group)
    }

    /// Puts a composite in front of a group's output, after whatever was there.
    pub(super) fn add_composite(&mut self, group: &Id, flatten: bool) -> Result<Id> {
        let mut node = Node::new(super::COMPOSITE);
        if flatten {
            node.params.push(("flatten".into(), Value::Bool(true)));
        }
        let output = get(&self.scene.groups, group)?.output_position;
        node.position = output;
        let id = Id::new("n");
        self.push(Edit::Node(id.clone(), Some(Arc::new(node))));
        self.edit_group(group, |g| {
            g.nodes.push(id.clone());
            g.output_position = output.map(|p| [p[0] + STEP, p[1]]);
        })?;
        for w in self.unwire(|w| w.is_image() && w.to == *group) {
            self.push(Edit::Wire(Id::new("w"), Some(Arc::new(Wire { to: id.clone(), ..Wire::clone(&w) }))));
        }
        self.wire(&id, group, "image", true);
        Ok(id)
    }

    /// Adds a wire unless there already is one, or the input is taken.
    pub(super) fn wire_once(&mut self, from: &Id, to: &Id, socket: &str, automatic: bool) {
        let several = takes_several(&self.scene, to);
        let taken = |w: &Arc<Wire>| w.to == *to && w.socket == socket && (w.from == *from || !several && !super::beside(&self.scene, &w.from, from));
        if from != to && !self.scene.wires.values().any(taken) {
            self.wire(from, to, socket, automatic);
        }
    }

    /// Repeats a wire between the copies of what it connects.
    pub(super) fn rewire(&mut self, wire: &Wire, names: &BTreeMap<Id, Id>) {
        let new = |id: &Id| names.get(id).unwrap_or(id).clone();
        let wire = Wire { from: new(&wire.from), to: new(&wire.to), ..wire.clone() };
        self.push(Edit::Wire(Id::new("w"), Some(Arc::new(wire))));
    }

    /// Copied nodes that name something that was copied with them, such as a
    /// layer with a peg, use the copy.
    pub(super) fn rename_ids(&mut self, names: &BTreeMap<Id, Id>) -> Result<()> {
        fn rename(value: &mut Value, names: &BTreeMap<Id, Id>) -> bool {
            match value {
                Value::Array(all) => all.iter_mut().fold(false, |any, v| rename(v, names) | any),
                Value::Object(all) => all.iter_mut().fold(false, |any, (_, v)| rename(v, names) | any),
                v => match v.as_id().ok().and_then(|id| names.get(&id)) {
                    Some(new) => {
                        *v = Value::id(new);
                        true
                    }
                    None => false,
                },
            }
        }
        for id in names.values() {
            let Ok(mut node) = get(&self.scene.nodes, id) else { continue };
            if node.params.iter_mut().fold(false, |any, (_, v)| rename(v, names) | any) {
                self.push(Edit::Node(id.clone(), Some(Arc::new(node))));
            }
        }
        Ok(())
    }

    fn set_position(&mut self, id: &Id, position: Option<[f32; 2]>) -> Result<()> {
        if let Ok(mut layer) = get(&self.scene.layers, id) {
            layer.position = position;
            self.push(Edit::Layer(id.clone(), Some(Arc::new(layer))));
        } else if let Ok(mut node) = get(&self.scene.nodes, id) {
            node.position = position;
            self.push(Edit::Node(id.clone(), Some(Arc::new(node))));
        } else {
            self.edit_group(id, |g| g.position = position)?;
        }
        Ok(())
    }

    /// Removes a row or node, and everything on it. Nodes and cels that blocks
    /// place are kept, since undoing or pasting may need them. A layer that has
    /// nothing left goes too.
    fn remove(&mut self, id: &Id) -> Result<()> {
        if let Some(on) = self.scene.layer_of(id).cloned() {
            let blocks = self.scene.layers[&on].blocks.clone();
            let gone: Vec<Id> = blocks.into_iter().filter(|b| self.scene.blocks.get(b).is_some_and(|b| b.places == *id)).collect();
            self.edit_layer(&on, |l| l.blocks.retain(|b| !gone.contains(b)))?;
            gone.into_iter().for_each(|b| self.push(Edit::Block(b, None)));
            self.unwire_outer(id);
            let left = &self.scene.layers[&on];
            return if left.blocks.is_empty() && left.sounds.is_empty() { self.remove(&on) } else { Ok(()) };
        }
        let placed = self.scene.placed_with(id).cloned().filter(|p| p != id);
        if let Some(parent) = parent(&self.scene, id) {
            self.edit_group(&parent, |g| {
                g.rows.retain(|r| r != id);
                g.nodes.retain(|n| n != id);
            })?;
        }
        self.unwire(|w| w.from == *id || w.to == *id);
        if let Ok(layer) = get(&self.scene.layers, id) {
            super::ends(&self.scene, id).iter().for_each(|placed| self.unwire_outer(placed));
            self.push(Edit::Layer(id.clone(), None));
            layer.blocks.iter().for_each(|b| self.push(Edit::Block(b.clone(), None)));
        } else if let Ok(group) = get(&self.scene.groups, id) {
            for inner in group.rows.iter().chain(&group.nodes) {
                self.remove(inner)?;
            }
            self.push(Edit::Group(id.clone(), None));
        } else {
            get(&self.scene.nodes, id)?;
            self.push(Edit::Node(id.clone(), None));
        }
        // Without anything to draw with, the group shows no drawings.
        if let Some(places) = placed.filter(|p| self.scene.drawing_of(p).is_none()) {
            let blocks: Vec<(Id, Block)> = self.scene.blocks.iter().filter(|(_, b)| b.places == places && !b.cels.is_empty()).map(|(id, b)| (id.clone(), Block::clone(b))).collect();
            blocks.into_iter().for_each(|(id, b)| self.push(Edit::Block(id, Some(Arc::new(Block { cels: vec![], ..b })))));
        }
        Ok(())
    }

    fn unwire_outer(&mut self, id: &Id) {
        let node = self.scene.nodes.contains_key(id);
        self.unwire(|w| w.from == *id || node && w.to == *id);
    }

    /// Copies a row or node. `names` maps the originals to their copies.
    pub(super) fn copy(&mut self, id: &Id, names: &mut BTreeMap<Id, Id>, outer: bool) -> Result<Id> {
        let title = |name: &str| if outer { format!("{name} copy") } else { name.to_string() };
        let moved = |p: Option<[f32; 2]>| if outer { p.map(|p| p.map(|n| n + OFFSET)) } else { p };
        let new;
        if let Ok(mut layer) = get(&self.scene.layers, id) {
            new = Id::new("l");
            // The copies get nodes of their own, but share the cels of drawings.
            for b in &mut layer.blocks {
                let block = self.scene.blocks.get(b).cloned();
                *b = Id::new("b");
                let mut block = block.map(Arc::unwrap_or_clone);
                if let Some(block) = &mut block {
                    let known = names.contains_key(&block.places);
                    block.places = self.copy_shifted(&block.places, names, outer)?;
                    if outer && !known {
                        self.name_after(&block.places, &title(&layer.name))?;
                    }
                }
                self.push(Edit::Block(b.clone(), block.map(Arc::new)));
            }
            layer.sounds.iter_mut().for_each(|s| s.id = Id::new("a"));
            layer.name = title(&layer.name);
            self.push(Edit::Layer(new.clone(), Some(Arc::new(layer))));
        } else if let Ok(mut group) = get(&self.scene.groups, id) {
            new = Id::new("g");
            for inner in group.rows.iter_mut().chain(&mut group.nodes) {
                *inner = self.copy(inner, names, false)?;
            }
            (group.name, group.position) = (title(&group.name), moved(group.position));
            self.push(Edit::Group(new.clone(), Some(Arc::new(group))));
        } else {
            let mut node = get(&self.scene.nodes, id)?;
            new = Id::new("n");
            node.position = moved(node.position);
            self.push(Edit::Node(new.clone(), Some(Arc::new(node))));
        }
        names.insert(id.clone(), new.clone());
        Ok(new)
    }

    /// Gives copied nodes that are in the same drawing as before art of their own,
    /// which starts out the same. They get their timing from the same node.
    pub(super) fn own_art(&mut self, names: &BTreeMap<Id, Id>) -> Result<()> {
        let old = self.scene.clone();
        for (from, to) in names.iter().filter(|(from, _)| old.nodes.get(from).is_some_and(|n| n.draws())) {
            let node = &old.nodes[from];
            let cels: Vec<Id> = old.drawings_for(from).into_iter().filter_map(|d| old.drawings.get(d)).flat_map(|d| d.cels.iter().cloned()).collect();
            let new = self.free_own(from, &node.kind);
            for cel in cels {
                let has = |c: &Arc<Cel>| c.art.as_ref().map(|a| a.own(node.own.as_deref()).clone());
                if let Some(art) = self.scene.cels.get(&cel).and_then(has).filter(|a| Art { more: BTreeMap::new(), ..a.clone() } != Art::default()) {
                    self.change_art(&cel, |a| a.set_own(Some(&new), art))?;
                }
            }
            self.edit_node(to, |n| (n.own, n.tag) = (Some(new), None))?;
            for wire in old.wires.values().filter(|w| w.to == *from && w.socket == crate::TIMING && !names.contains_key(&w.from)) {
                self.wire_output(&wire.from, &wire.output, to, &wire.socket, false);
            }
        }
        Ok(())
    }

    /// Names a drawing after the layer that it is on.
    pub(super) fn name_after(&mut self, drawing: &Id, layer: &str) -> Result<()> {
        if !self.scene.groups.contains_key(drawing) {
            return Ok(());
        }
        let name = super::next_name(layer, self.scene.groups.values().map(|g| g.name.as_str()));
        self.edit_group(drawing, |g| g.name = name)
    }

    /// The copy of something on a layer, which is made if there is none yet.
    fn copy_shifted(&mut self, id: &Id, names: &mut BTreeMap<Id, Id>, shift: bool) -> Result<Id> {
        if let Some(new) = names.get(id) {
            return Ok(new.clone());
        }
        let new = self.copy(id, names, false)?;
        let at = self.scene.nodes.get(&new).map(|n| n.position).or(self.scene.groups.get(&new).map(|g| g.position)).flatten();
        if let Some(at) = at.filter(|_| shift) {
            self.set_position(&new, Some(at.map(|n| n + OFFSET)))?;
        }
        Ok(new)
    }
}

/// Moves things in the graph. `output` moves the output of the group `level`.
pub fn set_positions(scene: &Scene, items: &[(Id, [f32; 2])], output: Option<(&Id, [f32; 2])>) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    for (id, p) in items {
        b.set_position(id, Some(*p))?;
    }
    if let Some((level, p)) = output {
        b.edit_group(level, |g| g.output_position = Some(p))?;
    }
    Ok(b.done("Move nodes"))
}

/// Forgets where everything in a group is, so that it is arranged automatically.
pub fn reset_positions(scene: &Scene, level: &Id) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    get(&scene.groups, level)?;
    for id in members(scene, level) {
        b.set_position(id, None)?;
    }
    b.edit_group(level, |g| g.output_position = None)?;
    Ok(b.done("Organize"))
}

/// Adds a node that is active on every frame. It isn't connected to anything.
/// Without a position, the graph finds a free place for it.
/// Returns the node.
pub fn add_graph_node(scene: &Scene, group: &Id, mut node: Node, position: impl Into<Option<[f32; 2]>>) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let id = Id::new("n");
    super::count_from_block(scene, group, &mut node);
    node.position = position.into();
    node.always_active.get_or_insert(true);
    b.push(Edit::Node(id.clone(), Some(Arc::new(node))));
    b.edit_group(group, |g| g.nodes.push(id.clone()))?;
    Ok((b.done("Add node"), id))
}

/// Adds a node with a drawing of its own that has no block. So it isn't on the
/// timeline, and its drawing shows on every frame. It isn't connected to anything.
/// Returns the node.
pub fn add_free_drawing(scene: &Scene, group: &Id, mut node: Node, position: impl Into<Option<[f32; 2]>>) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let drawing = Id::new("d");
    b.push(Edit::Drawing(drawing.clone(), Some(Arc::default())));
    node.drawing = Some(drawing);
    let name = node.kind.rsplit('.').next().unwrap_or("cel").to_string();
    let first = add_graph_node(&b.scene, group, node, position)?;
    first.0.edits.into_iter().for_each(|e| b.push(e));
    // In front of what is there.
    b.edit_group(group, |g| g.nodes.rotate_right(1))?;
    b.start_free(&first.1, &name)?;
    Ok((b.done("Add node"), first.1))
}

/// Removes every wire between something and what is outside of it.
pub fn disconnect_all(scene: &Scene, id: &Id) -> Transaction {
    let mut b = Builder::new(scene);
    b.unwire(|w| scene.nodes.contains_key(id) && w.to == *id || w.from == *id);
    b.done("Disconnect")
}

/// Brings something new into the picture. An effect goes between its group's
/// composite and output, so that it changes the whole group. What makes a picture by
/// itself goes to the composite, where it is behind everything that has a row. Does
/// nothing if it goes somewhere already.
pub fn show(scene: &Scene, id: &Id) -> Result<Transaction> {
    let home = parent(scene, id).ok_or(Refused::NotHere)?;
    let mut b = Builder::new(scene);
    if scene.is_effect(id) {
        b.put_last(id, &home)?;
    } else if !scene.wires.values().any(|w| w.is_picture() && w.from == *id) {
        let composite = match b.composite(&home) {
            Some(id) => id,
            None => b.add_composite(&home, false)?,
        };
        b.wire_once(id, &composite, "image", true);
    }
    Ok(b.done("Show"))
}

/// Changes one of a node's settings. A Brush that becomes a sketch goes behind the lines
/// of its drawing.
pub fn set_param(scene: &Scene, node_id: &Id, name: &str, value: Value) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let mut node = get(&scene.nodes, node_id)?;
    match node.params.iter_mut().find(|(key, _)| key == name) {
        Some((_, old)) => *old = value,
        None => node.params.push((name.into(), value)),
    }
    let becomes = name == super::SKETCH && node.is_sketch() && !scene.nodes[node_id].is_sketch();
    b.push(Edit::Node(node_id.clone(), Some(Arc::new(node))));
    if becomes {
        b.sketch_behind(node_id)?;
    }
    Ok(b.done("Change setting"))
}

/// Renames a layer, a group or a node. A node without a name goes by its type.
pub fn rename(scene: &Scene, id: &Id, name: &str) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    if let Ok(mut layer) = get(&scene.layers, id) {
        layer.name = name.into();
        b.push(Edit::Layer(id.clone(), Some(Arc::new(layer))));
    } else if scene.nodes.contains_key(id) {
        b.edit_node(id, |n| n.name = Some(name.to_string()).filter(|n| !n.trim().is_empty()))?;
    } else {
        b.edit_group(id, |g| g.name = name.into())?;
    }
    Ok(b.done("Rename"))
}

/// Puts a node into the wire between two others. A layer stands for everything
/// on it.
pub fn insert(scene: &Scene, node: &Id, from: &Id, to: &Id) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    if b.is_after_composite(node) {
        b.lift(node, &[]);
    }
    b.unwire(|w| w.is_image() && w.from == *node && w.automatic);
    let from = super::ends(scene, from);
    let before = b.unwire(|w| from.contains(&w.from) && w.to == *to && w.is_image());
    before.iter().for_each(|w| b.wire_once(&w.from, node, "image", false));
    b.wire_once(node, to, "image", before.iter().all(|w| w.automatic));
    Ok(b.done("Insert node"))
}

/// Deletes rows and nodes. With `reconnect`, whatever fed them feeds what they
/// fed instead. Otherwise it goes back to its group's composite.
pub fn remove_items(scene: &Scene, ids: &[Id], reconnect: bool) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    for id in ids {
        // A layer that lost its last node is gone already.
        let known = b.scene.nodes.contains_key(id) || b.scene.layers.contains_key(id) || b.scene.groups.contains_key(id);
        if !known && (scene.layers.contains_key(id) || scene.nodes.contains_key(id) || scene.groups.contains_key(id)) {
            continue;
        }
        for part in super::ends(&b.scene, id) {
            let layer = b.scene.layer_of(&part).cloned();
            b.take_out(&part, layer.as_ref(), reconnect);
        }
        // What is inside a group had wires to the outside, too.
        let inside: BTreeSet<Id> = b.scene.groups.get(id).map(|_| members(&b.scene, id).into_iter().cloned().collect()).unwrap_or_default();
        let sources = b.wires(|w| w.is_picture() && inside.contains(&w.to) && !inside.contains(&w.from) && w.from != *id);
        b.remove(id)?;
        let left = |b: &Builder, id: &Id| b.scene.nodes.contains_key(id) || b.scene.groups.contains_key(id);
        for (_, w) in sources.iter().filter(|(_, w)| left(&b, &w.from)).collect::<Vec<_>>() {
            b.restore_automatic(&w.from);
        }
    }
    Ok(b.done(if reconnect { "Delete and reconnect" } else { "Delete" }))
}

/// Copies rows and nodes, with the wires between them. Copied layers show the
/// same drawings as the originals. Something on a layer gets a new layer. Returns the copies in the same order.
pub fn duplicate(scene: &Scene, ids: &[Id]) -> Result<(Transaction, Vec<Id>)> {
    let mut b = Builder::new(scene);
    let mut names = BTreeMap::new();
    let mut out = vec![];
    // Copies of things on a layer need a layer, which has nothing else on it.
    let mut layers: BTreeMap<Id, Id> = BTreeMap::new();
    for id in ids {
        let home = parent(scene, id).ok_or_else(|| Refused::NotFound(id.clone()))?;
        if let Some(on) = scene.layer_of(id) {
            if !layers.contains_key(on) {
                let chosen = |b: &Id| scene.blocks.get(b).is_some_and(|b| ids.contains(&b.places));
                let whole = get(&scene.layers, on)?;
                let part = Layer { blocks: whole.blocks.iter().filter(|b| chosen(b)).cloned().collect(), sounds: vec![], ..whole.clone() };
                b.push(Edit::Layer(on.clone(), Some(Arc::new(part))));
                let new = b.copy(on, &mut names, true)?;
                b.push(Edit::Layer(on.clone(), Some(Arc::new(whole))));
                // Whatever refers to the layer still means the original.
                names.remove(on);
                b.edit_group(&home, |g| {
                    let at = g.rows.iter().position(|r| r == on).unwrap_or(0);
                    g.rows.insert(at, new.clone());
                })?;
                layers.insert(on.clone(), new);
            }
            out.push(names[id].clone());
            continue;
        }
        let mut copied = BTreeMap::new();
        let new = b.copy(id, &mut copied, true)?;
        b.own_art(&copied)?;
        names.extend(copied);
        b.edit_group(&home, |g| {
            // Just in front of the original.
            match g.rows.iter().position(|r| r == id) {
                Some(i) => g.rows.insert(i, new.clone()),
                None => {
                    let at = g.nodes.iter().position(|n| n == id).unwrap_or(g.nodes.len());
                    g.nodes.insert(at, new.clone());
                }
            }
        })?;
        out.push(new);
    }
    for (_, w) in b.wires(|w| names.contains_key(&w.from) && names.contains_key(&w.to)) {
        b.rewire(&w, &names);
    }
    b.rename_ids(&names)?;
    for id in &out {
        super::ends(&b.scene, id).iter().for_each(|id| b.restore_automatic(id));
    }
    Ok((b.done("Duplicate"), out))
}

/// Puts rows and nodes of one group into a new group inside it. The picture
/// stays the same, unless something outside belongs between them in depth. Then
/// they come together at the front one. Returns the new group.
pub fn group_items(scene: &Scene, ids: &[Id], name: &str) -> Result<(Transaction, Id)> {
    let home = ids.first().and_then(|id| parent(scene, id)).ok_or(Refused::NotHere)?;
    if ids.iter().any(|id| parent(scene, id).as_ref() != Some(&home)) {
        return Err(Refused::NotHere);
    }
    // Layers go as a whole.
    let picked: BTreeSet<&Id> = ids.iter().map(|id| scene.layer_of(id).unwrap_or(id)).collect();
    let all: Vec<Id> = picked.iter().flat_map(|id| super::ends(scene, id)).collect();
    let chosen: BTreeSet<&Id> = all.iter().collect();
    let mut b = Builder::new(scene);
    let id = Id::new("g");
    let old = get(&scene.groups, &home)?;
    let mut group = Group::new(name);
    group.rows = old.rows.iter().filter(|r| picked.contains(r)).cloned().collect();
    group.nodes = old.nodes.iter().filter(|n| chosen.contains(n)).cloned().collect();
    // Without a row in it, it is only in the graph as well.
    let has_row = !group.rows.is_empty() || !holds_rows(scene, &home);
    b.push(Edit::Group(id.clone(), Some(Arc::new(group))));
    // In a drawing, the order of the nodes says what is in front.
    let order = composite(scene, &home).filter(|_| !holds_rows(scene, &home)).map(|c| {
        let mut all = crate::order::inputs(scene).remove(&c).unwrap_or_default();
        let front = all.iter().position(|n| chosen.contains(*n)).unwrap_or(0);
        all.insert(front, &id);
        all.retain(|n| !chosen.contains(*n));
        (c, all.into_iter().cloned().collect::<Vec<_>>())
    });
    // Nodes have no row, so a group of only nodes goes where its input is.
    let mut feeding: BTreeSet<Id> = all.iter().cloned().collect();
    loop {
        let more = scene.wires.values().filter(|w| w.is_image() && feeding.contains(&w.to) && !feeding.contains(&w.from));
        let more: Vec<Id> = more.map(|w| w.from.clone()).collect();
        if more.is_empty() {
            break;
        }
        feeding.extend(more);
    }
    b.edit_group(&home, |g| {
        let chosen_row = g.rows.iter().position(|r| picked.contains(r));
        let feeds = |r: &Id| super::ends(scene, r).iter().any(|id| feeding.contains(id));
        let front = chosen_row.or_else(|| g.rows.iter().position(feeds)).unwrap_or(g.rows.len());
        g.rows.retain(|r| !picked.contains(r));
        g.nodes.retain(|n| !chosen.contains(n));
        if has_row { g.rows.insert(front, id.clone()) } else { g.nodes.insert(0, id.clone()) }
    })?;

    // If everything that leaves goes to the same place, it can go through the
    // group's own output. Otherwise only what went to the composite does, and
    // the other wires go on crossing the group's edge.
    let leaving = b.wires(|w| w.is_image() && chosen.contains(&w.from) && !chosen.contains(&w.to));
    let targets: BTreeSet<(&Id, &str)> = leaving.iter().map(|(_, w)| (&w.to, w.socket.as_str())).collect();
    let target = match targets.iter().collect::<Vec<_>>()[..] {
        [one] => Some((one.0.clone(), one.1.to_string())),
        _ => composite(scene, &home).map(|c| (c, "image".to_string())).filter(|t| targets.contains(&(&t.0, t.1.as_str()))),
    };
    let through = match &target {
        Some((to, socket)) => b.unwire(|w| w.is_image() && chosen.contains(&w.from) && w.to == *to && w.socket == *socket),
        None => vec![],
    };
    match &through[..] {
        // The composite that was chosen can go on doing its job.
        [one] if is_composite(scene, &one.from) => b.wire(&one.from, &id, "image", true),
        _ => {
            let inner = b.add_composite(&id, false)?;
            through.iter().for_each(|w| b.wire_once(&w.from, &inner, "image", true));
        }
    }
    if let Some((to, socket)) = target {
        b.wire(&id, &to, &socket, through.iter().all(|w| w.automatic));
    }
    if let Some((composite, order)) = order.filter(|o| b.scene.nodes.contains_key(&o.0)) {
        b.edit_node(&composite, |n| {
            n.params.retain(|(key, _)| key != crate::order::ORDER);
            n.params.push((crate::order::ORDER.into(), Value::Array(order.iter().map(Value::id).collect())));
        })?;
    }
    Ok((b.done("Group"), id))
}

/// Replaces a group with what is in it. Returns those things.
pub fn ungroup(scene: &Scene, id: &Id) -> Result<(Transaction, Vec<Id>)> {
    let home = parent(scene, id).ok_or(Refused::NotHere)?;
    let mut b = Builder::new(scene);
    // Its composite isn't needed if what comes next can take several inputs.
    let shown = scene.wires.values().find(|w| w.to == *id).map(|w| w.from.clone()).filter(|c| {
        let flat = |n: &Node| n.params.iter().any(|(key, v)| key == "flatten" && *v == Value::Bool(true));
        let only_here = scene.wires.values().filter(|w| w.is_image()).all(|w| w.from != *c || w.to == *id);
        let single = scene.wires.values().any(|w| w.from == *id && !takes_several(scene, &w.to));
        is_composite(scene, c) && !flat(&scene.nodes[c]) && only_here && !single
    });
    let mut group = get(&scene.groups, id)?;
    group.nodes.retain(|n| Some(n) != shown.as_ref());
    let inside: Vec<Id> = members(scene, id).into_iter().filter(|n| Some(*n) != shown.as_ref()).cloned().collect();
    b.edit_group(&home, |g| {
        // One that is only in the graph has no row.
        let row = g.rows.iter().position(|r| r == id);
        let at = row.unwrap_or(0);
        g.rows.splice(at..at + usize::from(row.is_some()), group.rows.iter().cloned());
        g.nodes.retain(|n| n != id);
        g.nodes.extend(group.nodes.iter().cloned());
    })?;
    // The group's depth passes to its rows. Nodes have none of their own.
    if group.z != 0 {
        for row in &group.rows {
            if let Ok(mut layer) = get(&b.scene.layers, row) {
                layer.z = layer.z.saturating_add(group.z);
                b.push(Edit::Layer(row.clone(), Some(Arc::new(layer))));
            } else {
                b.edit_group(row, |g| g.z = g.z.saturating_add(group.z))?;
            }
        }
    }
    let feeding = b.unwire(|w| w.to == *shown.as_ref().unwrap_or(id));
    if let Some(composite) = shown {
        b.unwire(|w| w.from == composite);
        b.push(Edit::Node(composite, None));
    }
    let leaving = b.unwire(|w| w.from == *id);
    for from in &feeding {
        for to in &leaving {
            b.wire_once(&from.from, &to.to, &to.socket, to.automatic && from.automatic);
        }
    }
    b.push(Edit::Group(id.clone(), None));
    Ok((b.done("Ungroup"), inside))
}

/// Where something is on the timeline, for moving it in front of something else.
#[derive(Debug, PartialEq)]
enum Spot {
    /// A row of the group.
    Row(Id),
    /// One of the group's own nodes, which feed the same composite.
    Node(Id),
}

impl Builder {
    /// Things that were moved go by the timeline again, wherever a composite had
    /// an order of its own.
    pub(super) fn forget_order(&mut self, moved: &[Id]) -> Result<()> {
        let with: Vec<Id> = self.scene.nodes.iter().filter(|(_, n)| n.params.iter().any(|p| p.0 == ORDER)).map(|(id, _)| id.clone()).collect();
        for id in with {
            let left: Vec<Id> = order::chosen(&self.scene.nodes[&id]).into_iter().filter(|i| !moved.contains(i)).collect();
            self.set_order(&id, &left)?;
        }
        Ok(())
    }

    fn set_order(&mut self, composite: &Id, all: &[Id]) -> Result<()> {
        if order::chosen(&get(&self.scene.nodes, composite)?) == all {
            return Ok(());
        }
        self.edit_node(composite, |n| {
            n.params.retain(|(key, _)| key != ORDER);
            if all.len() > 1 {
                n.params.push((ORDER.into(), Value::Array(all.iter().map(Value::id).collect())));
            }
        })
    }

    /// What decides the place of an input among the others of its group.
    fn spot(&self, inputs: &BTreeMap<&Id, Vec<&Id>>, home: &Group, id: &Id, depth: u32) -> Option<Spot> {
        let row = self.scene.layer_of(id).unwrap_or(id);
        if home.rows.contains(row) {
            return Some(Spot::Row(row.clone()));
        }
        // A node goes where the front thing that feeds it is.
        match inputs.get(id).and_then(|from| from.first()) {
            Some(first) if depth < 100 => self.spot(inputs, home, first, depth + 1),
            _ => home.nodes.contains(id).then(|| Spot::Node(id.clone())),
        }
    }
}

/// Moves an input of a composite just in front of another one, or behind the last
/// one without `before`. Everything on one layer goes together.
///
/// If the rows of the timeline can be moved to get this order, they are, so that
/// both go on saying the same. Otherwise the composite gets an order of its own.
pub fn reorder_input(scene: &Scene, composite: &Id, moved: &Id, before: Option<&Id>) -> Result<Transaction> {
    let now: Vec<Id> = order::inputs(scene).get(composite).into_iter().flatten().map(|id| (*id).clone()).collect();
    if !now.contains(moved) || !is_composite(scene, composite) {
        return Err(Refused::NotHere);
    }
    let layer = |id: &Id| scene.layer_of(id);
    let together = |id: &Id| id == moved || layer(id).is_some() && layer(id) == layer(moved);
    let (own, mut wanted): (Vec<Id>, Vec<Id>) = now.iter().cloned().partition(together);
    // In front of all that shares a layer with the other one.
    let at = before.and_then(|b| wanted.iter().position(|id| id == b || layer(id).is_some() && layer(id) == layer(b))).unwrap_or(wanted.len());
    if before.is_some_and(together) {
        return Ok(Transaction::new("Reorder", vec![]));
    }
    let beside = wanted.get(at).map(|id| (id.clone(), true)).or(at.checked_sub(1).map(|i| (wanted[i].clone(), false)));
    wanted.splice(at..at, own);
    if wanted == now {
        return Ok(Transaction::new("Reorder", vec![]));
    }
    let named = |t: Transaction| Transaction { label: "Reorder".into(), ..t };
    let by_timeline = || -> Option<Transaction> {
        let mut b = Builder::new(scene);
        b.set_order(composite, &[]).ok()?;
        let home = parent(scene, composite)?;
        let record = scene.groups.get(&home)?;
        let inputs = order::inputs(scene);
        let (other, front) = beside?;
        let spots = [moved, &other].map(|id| b.spot(&inputs, record, id, 0));
        let first = match spots {
            [Some(Spot::Row(row)), Some(Spot::Row(other))] if row != other => {
                let place = if front { super::Place::Above(other) } else { super::Place::Below(other) };
                b.done("").then(scene, |s| super::move_row(s, &row, &place)).ok()?
            }
            [Some(Spot::Node(node)), Some(Spot::Node(other))] if node != other => {
                b.edit_group(&home, |g| {
                    g.nodes.retain(|n| *n != node);
                    let at = g.nodes.iter().position(|n| *n == other).unwrap_or(0) + usize::from(!front);
                    g.nodes.insert(at, node);
                })
                .ok()?;
                b.done("")
            }
            _ => return None,
        };
        let after = scene.with(&first);
        let same = order::inputs(&after).get(composite).is_some_and(|all| all.iter().copied().eq(&wanted));
        same.then_some(first)
    };
    if let Some(change) = by_timeline() {
        return Ok(named(change));
    }
    let mut b = Builder::new(scene);
    b.set_order(composite, &wanted)?;
    Ok(named(b.done("")))
}

/// Makes something follow a node that gives a peg, such as one that moves along a
/// path. `follower` is an effect with a setting called `setting` for the peg, and
/// `source` gives it by `output`. Returns the source.
pub fn follow_node(scene: &Scene, item: &Id, follower: Node, setting: &str, mut source: Node, output: &str) -> Result<(Transaction, Id)> {
    let home = parent(scene, item).ok_or(Refused::NotHere)?;
    let (first, follower) = super::follow_peg(scene, item, follower, setting, Value::Null)?;
    let id = Id::new("n");
    source.always_active.get_or_insert(true);
    let t = first.then(scene, |s| {
        let mut b = Builder::new(s);
        b.edit_node(&follower, |n| n.params.retain(|(key, _)| key != setting))?;
        b.push(Edit::Node(id.clone(), Some(Arc::new(source))));
        b.edit_group(&home, |g| g.nodes.push(id.clone()))?;
        b.wire_output(&id, output, &follower, setting, false);
        Ok(b.done("Follow a path"))
    })?;
    Ok((t, id))
}

/// Applies a transformation to something again and again. `step` is the effect that
/// does it and `peg` has the transformation. With `marks`, a node like that says when,
/// and gets a mark on a frame. Otherwise every new drawing on the layer `item` does.
/// Returns the peg.
pub fn move_in_steps(scene: &Scene, item: &Id, step: Node, peg: Node, marks: Option<(Node, i32)>) -> Result<(Transaction, Id)> {
    let (first, peg) = follow_node(scene, item, step, "each", peg, "transformation")?;
    let label = "Move in steps";
    let after = scene.with(&first);
    let step = after.wires.values().find(|w| w.from == peg).map(|w| w.to.clone()).ok_or(Refused::NotHere)?;
    let t = match marks {
        Some((node, frame)) => {
            let home = parent(&after, &step).ok_or(Refused::NotHere)?;
            let (new, marks) = add_graph_node(&after, &home, node, None)?;
            let t = new.then(&after, |s| super::add_list_key(s, &marks, super::MARKS, &Arc::default(), frame))?;
            t.then(&after, |s| super::connect_value(s, &marks, super::MARKS, &step, "when"))?
        }
        None => super::connect_value(&after, item, crate::TIMING, &step, "when")?,
    };
    let t = first.then(scene, |_| Ok::<_, Refused>(t))?;
    Ok((Transaction { label: label.into(), ..t }, peg))
}
