//! Nodes that already exist, as blocks on the timeline.

use super::{Builder, Refused, Result, get, layers_with, parent};
use crate::edit::{Edit, Transaction};
use crate::record::*;
use crate::scene::Scene;
use crate::{Id, Preset, Tag};
use std::collections::BTreeSet;
use std::sync::Arc;

impl Builder {
    /// What came from the graph stays there when its last block is deleted. That is an
    /// effect that is always active, or a drawing that was made there. What is left on
    /// its layer comes after it.
    pub(super) fn return_to_graph(&mut self, block: &Block, layer: &Id) -> Result<()> {
        let scene = &self.scene;
        let drawn = |id: &Id| scene.nodes.get(id).is_some_and(|n| n.drawing.is_some() && n.always_active == Some(true));
        let from_graph = match scene.groups.contains_key(&block.places) {
            true => scene.drawing_of(&block.places).is_none() || scene.nodes_in(&block.places).into_iter().any(drawn),
            false => scene.is_always_active(&block.places) || drawn(&block.places),
        };
        let Some(home) = parent(scene, layer).filter(|_| from_graph && layers_with(scene, &block.places).is_empty()) else { return Ok(()) };
        self.shift_keys(&block.places, block.start)?;
        self.edit_group(&home, |g| g.nodes.insert(0, block.places.clone()))?;
        if self.scene.groups.contains_key(&block.places) || self.scene.nodes[&block.places].draws() {
            return Ok(());
        }
        // Two that did the same job would now both show what they change.
        let id = &block.places;
        let ends = |scene: &Scene, id: &Id| -> [BTreeSet<Id>; 2] {
            let images = || scene.wires.values().filter(|w| w.is_image());
            [images().filter(|w| w.to == *id).map(|w| w.from.clone()).collect(), images().filter(|w| w.from == *id).map(|w| w.to.clone()).collect()]
        };
        let own = ends(&self.scene, id);
        let beside: Vec<Id> = self.scene.placed_on(layer).into_iter().filter(|o| !own[0].is_empty() && ends(&self.scene, o) == own).cloned().collect();
        if !beside.is_empty() {
            self.unwire(|w| w.is_image() && (w.from == *id || beside.contains(&w.to)));
            beside.iter().for_each(|o| self.wire(id, o, "image", false));
        }
        Ok(())
    }

    /// Moves the keyframes of something that a block places, and of what is in it.
    fn shift_keys(&mut self, places: &Id, by: i32) -> Result<()> {
        let nodes: Vec<Id> = if self.scene.nodes.contains_key(places) { vec![places.clone()] } else { self.scene.nodes_in(places).into_iter().cloned().collect() };
        for id in nodes.iter().filter(|id| self.scene.nodes.get(*id).is_some_and(|n| !n.keys.is_empty())).cloned().collect::<Vec<_>>() {
            self.edit_node(&id, |n| n.keys.values_mut().flatten().for_each(|k| k.frame = k.frame.saturating_add(by)))?;
        }
        Ok(())
    }

    /// The frontmost row that feeds something, or else the front.
    fn row_before(&self, home: &Group, id: &Id) -> usize {
        let (mut seen, mut stack) = (BTreeSet::new(), vec![id]);
        let mut found = home.rows.len();
        while let Some(id) = stack.pop().filter(|_| seen.len() < 100_000) {
            if !seen.insert(id) {
                continue;
            }
            match home.rows.iter().position(|r| r == id || self.scene.layer_of(id) == Some(r)) {
                Some(i) => found = found.min(i),
                None => stack.extend(self.scene.wires.values().filter(|w| w.is_image() && w.to == *id).map(|w| &w.from)),
            }
        }
        if found == home.rows.len() { 0 } else { found }
    }
}

/// Adds a block at a frame with something that exists: an effect or a drawing
/// that already has blocks, or one that is only in the graph. The first
/// kind goes on the layer it is on, since nothing can be on two. The second kind
/// goes on `layer` if that is empty, or else on a new one called `name`, and is
/// `length` frames long. Returns the layer.
pub fn place(scene: &Scene, item: &Id, layer: Option<&Id>, name: &str, frame: i32, length: i32) -> Result<(Transaction, Id)> {
    if length < 1 || frame < 0 {
        return Err(Refused::TooShort);
    }
    let mut b = Builder::new(scene);
    let id = Id::new("b");
    if let Some(on) = layers_with(scene, item).first() {
        let blocks = || scene.layers[on].blocks.iter().filter_map(|b| scene.blocks.get(b));
        // Like the block before it.
        let like = |b: &&Arc<Block>| b.places == *item;
        let before = blocks().filter(like).filter(|b| b.start <= frame).max_by_key(|b| b.start);
        let mut block = Block::clone(before.or(blocks().find(like)).ok_or(Refused::NotHere)?);
        let next = blocks().map(|b| b.start).filter(|s| *s > frame).min().unwrap_or(i32::MAX);
        let next = if frame < scene.info.length { next.min(scene.info.length) } else { next };
        block.start = frame;
        block.visible_length = block.visible_length.min(next - frame);
        if !block.looping {
            block.content_length = block.visible_length;
            block.cels.retain(|(frame, _)| *frame < block.content_length);
        }
        b.attach(&id, block, on)?;
        return Ok((b.done("Place node"), on.clone()));
    }

    let home = parent(scene, item).ok_or(Refused::NotHere)?;
    let node = scene.nodes.get(item);
    // The parts of a drawing are placed together, and composites hold a group
    // together. What follows another drawing goes by that.
    if node.is_some_and(|n| n.kind == super::COMPOSITE || n.draws() && n.drawing.is_none()) || !super::is_free(scene, item) {
        return Err(Refused::NotHere);
    }
    let drawn = scene.drawing_of(item).and_then(|d| scene.drawings.get(d));
    let empty = |l: &&Id| scene.layers.get(*l).is_some_and(|r| r.blocks.is_empty()) && parent(scene, l).as_ref() == Some(&home);
    let on = match layer.filter(empty) {
        Some(layer) => layer.clone(),
        None => {
            let new = Id::new("l");
            b.push(Edit::Layer(new.clone(), Some(Arc::new(Layer::new(name)))));
            let group = get(&scene.groups, &home)?;
            // What is in front stays the same.
            let at = if drawn.is_some() || node.is_none() { 0 } else { b.row_before(&group, item) };
            b.edit_group(&home, |g| g.rows.insert(at, new.clone()))?;
            new
        }
    };
    b.edit_group(&home, |g| g.nodes.retain(|n| n != item))?;
    // Its keyframes count from the block, and stay on the same frames.
    let nodes = if node.is_some() { vec![item] } else { scene.nodes_in(item) };
    let first = nodes.iter().filter_map(|n| scene.nodes.get(*n)).flat_map(|n| n.keys.values().flatten()).map(|k| k.frame).min().unwrap_or(frame);
    let start = frame.min(first).max(0);
    if node.is_some() {
        b.edit_node(item, |n| _ = n.always_active.get_or_insert(true))?;
    }
    b.shift_keys(item, -start)?;
    let mut block = Block::new(item.clone(), start, (frame - start).saturating_add(length));
    if let Some(drawn) = drawn {
        block.cels.extend(drawn.cels.first().map(|cel| (0, cel.clone())));
        // Later drawings on the layer are made like this one.
        let kind = node.map(|n| n.kind.clone());
        let parts: BTreeSet<&str> = nodes.iter().filter_map(|n| scene.nodes.get(*n)).filter(|n| n.drawing.is_some()).map(|n| &*n.kind).collect();
        let bitmap = kind.is_none() && parts.iter().eq([&super::BITMAP]);
        b.edit_layer(&on, |l| (l.node, l.preset) = (kind, if bitmap { Some(Preset::bitmap_id()) } else { l.preset.take() }))?;
    }
    b.attach(&id, block, &on)?;
    Ok((b.done("Place node"), on))
}

/// Whether an effect works on frames where no block shows it. For a layer, this
/// is for every effect on it.
pub fn set_always_active(scene: &Scene, id: &Id, on: bool) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let nodes: BTreeSet<Id> = match scene.layers.get(id) {
        Some(layer) => layer.blocks.iter().filter_map(|b| Some(scene.blocks.get(b)?.places.clone())).collect(),
        None => [id.clone()].into(),
    };
    let nodes: Vec<Id> = nodes.into_iter().filter(|n| scene.nodes.get(n).is_some_and(|n| !n.draws())).collect();
    if nodes.is_empty() {
        return Err(Refused::NotHere);
    }
    for node in nodes {
        b.edit_node(&node, |n| n.always_active = Some(on))?;
    }
    Ok(b.done(if on { "Always active" } else { "Only active in blocks" }))
}

/// The value of that setting. `None` if there is no effect to have it.
pub fn always_active(scene: &Scene, id: &Id) -> Option<bool> {
    if let Some(node) = scene.nodes.get(id).filter(|n| !n.draws()) {
        return Some(node.always_active.unwrap_or(layers_with(scene, id).is_empty()));
    }
    let blocks = scene.layers.get(id)?.blocks.iter().filter_map(|b| scene.blocks.get(b));
    let mut nodes = blocks.filter(|b| scene.nodes.get(&b.places).is_some_and(|n| !n.draws())).peekable();
    nodes.peek()?;
    Some(nodes.any(|b| scene.is_always_active(&b.places)))
}

/// Tags nodes, groups or layers, or takes the tags away with `None`. What is tagged stays on
/// the timeline while its group is closed there. In a drawing, this goes for the
/// same node in all drawings on the layer.
pub fn set_tagged(scene: &Scene, ids: &[Id], tag: Option<Tag>) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let mut all: BTreeSet<Id> = BTreeSet::new();
    for id in ids {
        all.extend(super::ends(scene, id));
        let Some(places) = scene.placed_with(id) else { continue };
        let beside = scene.layer_of(places).into_iter().flat_map(|l| scene.placed_on(l));
        if id == places {
            all.extend(beside.cloned());
        } else if let Some(node) = scene.nodes.get(id) {
            all.extend(beside.flat_map(|p| scene.nodes_in(p)).filter(|n| scene.nodes.get(n).is_some_and(|n| n.part() == node.part())).cloned());
        }
    }
    for id in all {
        if scene.nodes.contains_key(&id) {
            b.edit_node(&id, |n| n.tag = tag)?;
        } else {
            b.edit_group(&id, |g| g.tag = tag)?;
        }
    }
    Ok(b.done(if tag.is_some() { "Tag" } else { "Remove tag" }))
}
