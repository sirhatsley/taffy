//! Nodes that show part of a drawing, the onion skin, and frame rates.

use super::{Builder, Refused, Result, get, parent};
use crate::edit::{Edit, Transaction};
use crate::record::*;
use crate::scene::{Scene, SceneInfo};
use crate::Id;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The type of the node with a drawing's strokes. Every other part of the
/// drawing takes these as an input, which is where it gets its timing from.
pub const STROKE: &str = "core.stroke";
/// The name of that input, and of the output it is connected to.
pub const STROKES: &str = "strokes";

impl Builder {
    /// Adds a node to a drawing. It uses the drawing's cels, so it shows on the
    /// same frames as the strokes. It comes right behind them. Returns the node,
    /// or `None` if the drawing already has one of that type.
    pub(super) fn add_part(&mut self, group: &Id, mut node: Node) -> Result<Option<Id>> {
        let record = get(&self.scene.groups, group)?;
        let parts: Vec<(usize, Id, Arc<Node>)> = record.nodes.iter().enumerate().filter_map(|(i, n)| Some((i, n.clone(), self.scene.nodes.get(n)?.clone()))).collect();
        if parts.iter().any(|p| p.2.kind == node.kind) {
            return Ok(None);
        }
        let first = parts.iter().find(|p| p.2.kind == STROKE).or(parts.iter().find(|p| p.2.drawing.is_some()));
        let (at, stroke, drawn) = first.cloned().ok_or(Refused::NotADrawing)?;
        node.drawing = drawn.drawing.clone();
        let id = Id::new("n");
        self.push(Edit::Node(id.clone(), Some(Arc::new(node))));
        self.edit_group(group, |g| g.nodes.insert(at + 1, id.clone()))?;
        if drawn.kind == STROKE {
            self.wire_output(&stroke, STROKES, &id, STROKES, false);
        }
        if let Some(composite) = self.composite(group) {
            self.wire_once(&id, &composite, IMAGE, true);
        }
        Ok(Some(id))
    }
}

/// Adds a node to one drawing, given by its group. Returns the node.
pub fn add_part(scene: &Scene, group: &Id, node: Node) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let id = b.add_part(group, node)?.ok_or(Refused::NotHere)?;
    Ok((b.done("Add node"), id))
}

/// Adds a node that decides which cels a drawing shows, given by its group.
/// Returns the node.
pub fn add_timing(scene: &Scene, group: &Id, node: Node) -> Result<(Transaction, Id)> {
    let record = get(&scene.groups, group)?;
    let drawn = |kind: Option<&str>| {
        record.nodes.iter().find(|n| scene.nodes.get(n).is_some_and(|n| n.drawing.is_some() && kind.is_none_or(|k| n.kind == k)))
    };
    let to = drawn(Some(STROKE)).or(drawn(None)).ok_or(Refused::NotADrawing)?;
    let mut b = Builder::new(scene);
    let id = Id::new("n");
    b.push(Edit::Node(id.clone(), Some(Arc::new(node))));
    b.edit_group(group, |g| g.nodes.push(id.clone()))?;
    b.unwire(|w| w.to == *to && w.socket == TIMING);
    b.wire_output(&id, TIMING, to, TIMING, false);
    Ok((b.done("Add node"), id))
}

/// Adds a type of node to every drawing on a layer, and to the ones that will be
/// made there.
pub fn add_part_to_layer(scene: &Scene, layer: &Id, node: &Node) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let mut record = get(&scene.layers, layer)?;
    let groups: BTreeSet<&Id> = record.blocks.iter().filter_map(|b| Some(&scene.blocks.get(b)?.places)).collect();
    if groups.iter().any(|g| scene.drawing_of(g).is_none()) {
        return Err(Refused::NotADrawing);
    }
    for group in groups.into_iter().filter(|g| scene.groups.contains_key(g)) {
        b.add_part(group, node.clone())?;
    }
    if !record.parts.contains(&node.kind) {
        record.parts.push(node.kind.clone());
        b.push(Edit::Layer(layer.clone(), Some(Arc::new(record))));
    }
    Ok(b.done("Add to drawings"))
}

/// Removes a type of node from every drawing on a layer, and from the ones that
/// will be made there. What was drawn with it stays in the drawings, and is back
/// if the node is.
pub fn remove_part_from_layer(scene: &Scene, layer: &Id, kind: &str) -> Result<Transaction> {
    let mut record = get(&scene.layers, layer)?;
    let groups = record.blocks.iter().filter_map(|b| scene.groups.get(&scene.blocks.get(b)?.places));
    let nodes: BTreeSet<Id> = groups.flat_map(|g| &g.nodes).filter(|n| scene.nodes.get(n).is_some_and(|n| n.kind == kind && n.drawing.is_some())).cloned().collect();
    let nodes: Vec<Id> = nodes.into_iter().collect();
    let first = if nodes.is_empty() { Transaction::new("", vec![]) } else { super::remove_items(scene, &nodes, false)? };
    record.parts.retain(|p| p != kind);
    let edit = Edit::Layer(layer.clone(), Some(Arc::new(record)));
    let all = first.then(scene, |_| Ok(Transaction::new("", vec![edit])))?;
    Ok(Transaction { label: "Remove from drawings".into(), ..all })
}

/// The layers in a row, which is a layer itself or a group.
pub fn layers_in(scene: &Scene, row: &Id) -> Vec<Id> {
    let (mut out, mut seen, mut stack) = (vec![], BTreeSet::new(), vec![row]);
    while let Some(id) = stack.pop().filter(|_| seen.len() < 100_000) {
        if !seen.insert(id) {
            continue;
        }
        if scene.layers.contains_key(id) {
            out.push(id.clone());
        }
        stack.extend(scene.groups.get(id).into_iter().flat_map(|g| g.rows.iter().rev()));
    }
    out
}

/// Whether anything in a row can show in the onion skin.
pub fn in_onion_skin(scene: &Scene, row: &Id) -> bool {
    layers_in(scene, row).iter().any(|l| scene.layers[l].onion_skin)
}

/// Puts everything in a row into the onion skin, or leaves it out.
pub fn set_onion_skin(scene: &Scene, row: &Id, on: bool) -> Result<Transaction> {
    parent(scene, row).ok_or(Refused::NotHere)?;
    let mut b = Builder::new(scene);
    for id in layers_in(scene, row).into_iter().filter(|l| scene.layers[l].onion_skin != on) {
        let layer = Layer { onion_skin: on, ..get(&scene.layers, &id)? };
        b.push(Edit::Layer(id, Some(Arc::new(layer))));
    }
    Ok(b.done(if on { "Show in onion skin" } else { "Leave out of onion skin" }))
}

fn with_rates(scene: &Scene, label: &str, change: impl FnOnce(&mut Vec<(i32, i32)>)) -> Transaction {
    let mut info = SceneInfo::clone(&scene.info);
    change(&mut info.rates);
    info.rates.sort_unstable();
    Transaction::new(label, vec![Edit::Info(Arc::new(info))])
}

/// Changes for how many frames each picture stays, from a frame up to the next
/// change.
pub fn set_rate(scene: &Scene, frame: i32, step: i32) -> Result<Transaction> {
    if step < 1 || frame < 0 {
        return Err(Refused::TooShort);
    }
    Ok(with_rates(scene, "Change frame rate", |rates| {
        rates.retain(|r| r.0 != frame);
        rates.push((frame, step));
    }))
}

pub fn remove_rate(scene: &Scene, frame: i32) -> Result<Transaction> {
    Ok(with_rates(scene, "Remove frame rate", |rates| rates.retain(|r| r.0 != frame)))
}

/// Moves a change of rate to another frame. It replaces one that is there.
pub fn move_rate(scene: &Scene, from: i32, to: i32) -> Result<Transaction> {
    let step = scene.info.rates.iter().find(|r| r.0 == from).ok_or(Refused::NotHere)?.1;
    Ok(with_rates(scene, "Move frame rate", |rates| {
        rates.retain(|r| r.0 != from && r.0 != to.max(0));
        rates.push((to.max(0), step));
    }))
}
