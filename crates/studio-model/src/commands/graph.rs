//! Changes made in the graph view.
//!
//! A group's graph holds its rows (layers and groups), its own nodes, and one
//! output. Rows are also on the timeline, so grouping them here nests them there.

use super::{Builder, Refused, Result, get};
use crate::edit::{Edit, Transaction};
use crate::json::Value;
use crate::record::*;
use crate::scene::Scene;
use crate::Id;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The group that a row or node is directly in.
pub fn parent(scene: &Scene, id: &Id) -> Option<Id> {
    scene.groups.iter().find(|(_, g)| g.rows.contains(id) || g.nodes.contains(id)).map(|(id, _)| id.clone())
}

/// Whether a group is part of the timeline, rather than placed by a block.
pub fn holds_rows(scene: &Scene, id: &Id) -> bool {
    *id == Id::root() || scene.groups.values().any(|g| g.rows.contains(id))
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
    let here = |id: &&Id| own.rows.contains(id) || own.nodes.contains(id);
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
/// so without wires. Before format 3, effects accepted several wires.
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
    b.done("Upgrade")
}

const OFFSET: f32 = 30.0;
/// How far apart things that follow each other are in the graph.
const STEP: f32 = 214.0;

impl Builder {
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
        let taken = |w: &Arc<Wire>| w.to == *to && w.socket == socket && (!several || w.from == *from);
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
    /// place are kept, since other blocks may use them.
    fn remove(&mut self, id: &Id) -> Result<()> {
        if let Some(parent) = parent(&self.scene, id) {
            self.edit_group(&parent, |g| {
                g.rows.retain(|r| r != id);
                g.nodes.retain(|n| n != id);
            })?;
        }
        self.unwire(|w| w.from == *id || w.to == *id);
        if let Ok(layer) = get(&self.scene.layers, id) {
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
        Ok(())
    }

    /// Copies a row or node. `names` maps the originals to their copies.
    pub(super) fn copy(&mut self, id: &Id, names: &mut BTreeMap<Id, Id>, outer: bool) -> Result<Id> {
        let title = |name: &str| if outer { format!("{name} copy") } else { name.to_string() };
        let moved = |p: Option<[f32; 2]>| if outer { p.map(|p| p.map(|n| n + OFFSET)) } else { p };
        let new;
        if let Ok(mut layer) = get(&self.scene.layers, id) {
            new = Id::new("l");
            // Drawings are shared by the copies, but an effect is on one layer.
            let mut effects: BTreeMap<Id, Id> = BTreeMap::new();
            for b in &mut layer.blocks {
                let block = self.scene.blocks.get(b).cloned();
                *b = Id::new("b");
                let mut block = block.map(Arc::unwrap_or_clone);
                if let Some(block) = &mut block
                    && let Some(node) = self.scene.nodes.get(&block.places).filter(|n| n.drawing.is_none()).cloned()
                {
                    if !effects.contains_key(&block.places) {
                        let copy = Id::new("n");
                        self.push(Edit::Node(copy.clone(), Some(node)));
                        effects.insert(block.places.clone(), copy);
                    }
                    block.places = effects[&block.places].clone();
                }
                self.push(Edit::Block(b.clone(), block.map(Arc::new)));
            }
            layer.sounds.iter_mut().for_each(|s| s.id = Id::new("a"));
            (layer.name, layer.position) = (title(&layer.name), moved(layer.position));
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
    let group = get(&scene.groups, level)?;
    for id in group.rows.iter().chain(&group.nodes) {
        b.set_position(id, None)?;
    }
    b.edit_group(level, |g| g.output_position = None)?;
    Ok(b.done("Organize"))
}

/// Adds a node that is active on every frame. It isn't connected to anything.
/// Returns the node.
pub fn add_graph_node(scene: &Scene, group: &Id, mut node: Node, position: [f32; 2]) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let id = Id::new("n");
    node.position = Some(position);
    node.always_active.get_or_insert(true);
    b.push(Edit::Node(id.clone(), Some(Arc::new(node))));
    b.edit_group(group, |g| g.nodes.push(id.clone()))?;
    Ok((b.done("Add node"), id))
}

/// Changes one of a node's settings.
pub fn set_param(scene: &Scene, node_id: &Id, name: &str, value: Value) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let mut node = get(&scene.nodes, node_id)?;
    match node.params.iter_mut().find(|(key, _)| key == name) {
        Some((_, old)) => *old = value,
        None => node.params.push((name.into(), value)),
    }
    b.push(Edit::Node(node_id.clone(), Some(Arc::new(node))));
    Ok(b.done("Change setting"))
}

/// Renames a layer or group.
pub fn rename(scene: &Scene, id: &Id, name: &str) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    if let Ok(mut layer) = get(&scene.layers, id) {
        layer.name = name.into();
        b.push(Edit::Layer(id.clone(), Some(Arc::new(layer))));
    } else {
        b.edit_group(id, |g| g.name = name.into())?;
    }
    Ok(b.done("Rename"))
}

/// Puts a node into the wire between two others.
pub fn insert(scene: &Scene, node: &Id, from: &Id, to: &Id) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    b.unwire(|w| w.is_image() && w.from == *node && w.automatic);
    let before = b.unwire(|w| w.from == *from && w.to == *to && w.is_image());
    b.wire_once(from, node, "image", false);
    b.wire_once(node, to, "image", before.iter().all(|w| w.automatic));
    Ok(b.done("Insert node"))
}

/// Deletes rows and nodes. With `reconnect`, whatever fed them feeds what they
/// fed instead. Otherwise it goes back to its group's composite.
pub fn remove_items(scene: &Scene, ids: &[Id], reconnect: bool) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    for id in ids {
        // Values that went in or out just end.
        let (inputs, outputs) = (b.wires(|w| w.is_image() && w.to == *id), b.wires(|w| w.is_image() && w.from == *id));
        let mattes = b.wires(|w| w.to == *id && w.is_picture() && !w.is_image());
        b.remove(id)?;
        // A group's own composite went with it.
        let left = |id: &Id| b.scene.nodes.contains_key(id) || b.scene.layers.contains_key(id) || b.scene.groups.contains_key(id);
        let inputs: Vec<Arc<Wire>> = inputs.into_iter().map(|i| i.1).filter(|w| left(&w.from)).collect();
        let mattes: Vec<Id> = mattes.into_iter().map(|m| m.1.from.clone()).filter(left).collect();
        for input in &inputs {
            for (_, output) in outputs.iter().filter(|_| reconnect) {
                b.wire_once(&input.from, &output.to, &output.socket, output.automatic);
            }
            b.restore_automatic(&input.from);
        }
        mattes.iter().for_each(|from| b.restore_automatic(from));
    }
    Ok(b.done(if reconnect { "Delete and reconnect" } else { "Delete" }))
}

/// Copies rows and nodes, with the wires between them. Copied layers show the
/// same drawings as the originals. Returns the copies in the same order.
pub fn duplicate(scene: &Scene, ids: &[Id]) -> Result<(Transaction, Vec<Id>)> {
    let mut b = Builder::new(scene);
    let mut names = BTreeMap::new();
    let mut out = vec![];
    for id in ids {
        let home = parent(scene, id).ok_or_else(|| Refused::NotFound(id.clone()))?;
        let new = b.copy(id, &mut names, true)?;
        b.edit_group(&home, |g| {
            // Just in front of the original.
            match g.rows.iter().position(|r| r == id) {
                Some(i) => g.rows.insert(i, new.clone()),
                None => g.nodes.push(new.clone()),
            }
        })?;
        out.push(new);
    }
    for (_, w) in b.wires(|w| names.contains_key(&w.from) && names.contains_key(&w.to)) {
        b.rewire(&w, &names);
    }
    b.rename_ids(&names)?;
    out.iter().for_each(|id| b.restore_automatic(id));
    Ok((b.done("Duplicate"), out))
}

/// Puts rows and nodes of one group into a new group inside it. The picture
/// stays the same, unless something outside belongs between them in depth. Then
/// they come together at the front one. Returns the new group.
pub fn group_items(scene: &Scene, ids: &[Id], name: &str) -> Result<(Transaction, Id)> {
    let home = ids.first().and_then(|id| parent(scene, id)).ok_or(Refused::NotHere)?;
    if !holds_rows(scene, &home) || ids.iter().any(|id| parent(scene, id).as_ref() != Some(&home)) {
        return Err(Refused::NotHere);
    }
    let chosen: BTreeSet<&Id> = ids.iter().collect();
    let mut b = Builder::new(scene);
    let id = Id::new("g");
    let old = get(&scene.groups, &home)?;
    let mut group = Group::new(name);
    group.rows = old.rows.iter().filter(|r| chosen.contains(r)).cloned().collect();
    group.nodes = old.nodes.iter().filter(|n| chosen.contains(n)).cloned().collect();
    b.push(Edit::Group(id.clone(), Some(Arc::new(group))));
    // Nodes have no row, so a group of only nodes goes where its input is.
    let mut feeding: BTreeSet<Id> = ids.iter().cloned().collect();
    loop {
        let more = scene.wires.values().filter(|w| w.is_image() && feeding.contains(&w.to) && !feeding.contains(&w.from));
        let more: Vec<Id> = more.map(|w| w.from.clone()).collect();
        if more.is_empty() {
            break;
        }
        feeding.extend(more);
    }
    b.edit_group(&home, |g| {
        let chosen_row = g.rows.iter().position(|r| chosen.contains(r));
        let front = chosen_row.or_else(|| g.rows.iter().position(|r| feeding.contains(r))).unwrap_or(g.rows.len());
        g.rows.retain(|r| !chosen.contains(r));
        g.nodes.retain(|n| !chosen.contains(n));
        g.rows.insert(front, id.clone());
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
    let inside: Vec<Id> = group.rows.iter().chain(&group.nodes).cloned().collect();
    b.edit_group(&home, |g| {
        let at = g.rows.iter().position(|r| r == id).unwrap_or(0);
        g.rows.splice(at..=at, group.rows.iter().cloned());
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
