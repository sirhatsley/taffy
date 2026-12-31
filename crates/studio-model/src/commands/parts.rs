//! Nodes that show part of a drawing, the onion skin, and frame rates.

use super::{BITMAP, Builder, Refused, Result, get, parent};
use crate::edit::{Edit, Transaction};
use crate::record::*;
use crate::scene::{Scene, SceneInfo};
use crate::Id;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The type of the Brush node, with a drawing's strokes. The other parts of the
/// drawing get their timing from it. The ID is from when it was called Stroke.
pub const STROKE: &str = "core.stroke";
/// The type of the node with a drawing's fills.
pub const FILL: &str = "core.fill";
/// The name of the strokes as an output, and as the input of what changes them.
pub const STROKES: &str = "strokes";
/// The type of the node with a drawing's pegs. It makes no picture.
pub const DRAWING_PEG: &str = "core.drawingPeg";
/// The type of the node with a drawing's rough lines.
pub const SKETCH: &str = "core.sketch";

/// The name of the output with a drawing's pegs, and of a composite's input for
/// them. Anything else that they go to saves which peg it uses, and of which layer.
pub const PEGS: &str = "pegs";

/// What a part of a drawing gets from the Brush node. Those that the program
/// comes with only follow its timing. The others work with its strokes.
fn needs(kind: &str) -> &'static str {
    if [STROKE, FILL, SKETCH, DRAWING_PEG, BITMAP].contains(&kind) { TIMING } else { STROKES }
}

/// Before the Brush node had an output for its timing, the other parts of a
/// drawing were connected to its strokes. This says whether a wire is one of
/// those, given the types of the nodes at its ends.
pub(crate) fn is_old_timing(wire: &Wire, from: &str, to: &str) -> bool {
    wire.output == STROKES && wire.socket == STROKES && from == STROKE && needs(to) == TIMING
}

/// Whether a type of node in drawings makes a picture. The ones that are there
/// already tell.
fn makes_picture(scene: &Scene, part: &str) -> bool {
    let (kind, _) = split_part(part);
    let mut like = scene.nodes.iter().filter(|(_, n)| n.kind == kind && n.drawing.is_some()).peekable();
    let known = like.peek().is_some();
    kind != DRAWING_PEG && (!known || like.any(|(id, _)| scene.wires.values().any(|w| w.is_picture() && w.from == *id)))
}

impl Builder {
    /// Changes wires with strokes to wires with timing where only that is needed.
    pub(super) fn send_timing(&mut self) {
        let scene = self.scene.clone();
        let kind = |id: &Id| scene.nodes.get(id).map_or("", |n| &*n.kind);
        for (id, wire) in scene.wires.iter().filter(|(_, w)| is_old_timing(w, kind(&w.from), kind(&w.to))) {
            let timed = scene.wires.values().any(|w| w.to == wire.to && w.socket == TIMING);
            let new = Wire { output: TIMING.into(), socket: TIMING.into(), ..Wire::clone(wire) };
            self.push(Edit::Wire(id.clone(), if timed { None } else { Some(Arc::new(new)) }));
        }
    }

    /// A name for the art of a new node beside another one, which nothing else in
    /// their drawings has or had.
    pub(super) fn free_own(&self, beside: &Id, kind: &str) -> String {
        let drawings: BTreeSet<&Id> = self.scene.drawings_for(beside).into_iter().collect();
        next_own(&self.scene, &drawings, kind)
    }

    /// Adds a node to a drawing, or to a group in one. It uses the drawing's cels,
    /// so it shows on the same frames as the strokes. It comes right behind them,
    /// but strokes go to the front, fills behind any lines, and a picture to the
    /// back. Returns the node, or `None` if the drawing already has the same part.
    /// `shows` is whether it makes a picture.
    pub(super) fn add_part(&mut self, group: &Id, mut node: Node, shows: bool) -> Result<Option<Id>> {
        let record = get(&self.scene.groups, group)?;
        let parts: Vec<(usize, Id, Arc<Node>)> = record.nodes.iter().enumerate().filter_map(|(i, n)| Some((i, n.clone(), self.scene.nodes.get(n)?.clone()))).collect();
        // A new drawing has no block yet.
        let places = self.scene.placed_with(group).unwrap_or(group).clone();
        let all: Vec<(Id, Arc<Node>)> = self.scene.nodes_in(&places).into_iter().filter_map(|n| Some((n.clone(), self.scene.nodes.get(n)?.clone()))).filter(|n| n.1.drawing.is_some()).collect();
        if all.iter().any(|(_, n)| n.part() == node.part()) {
            return Ok(None);
        }
        let brush = all.iter().find(|(_, n)| n.kind == STROKE && n.own.is_none()).or(all.iter().find(|(_, n)| n.kind == STROKE)).map(|n| n.0.clone());
        let new = all.is_empty();
        let drawing = match all.first() {
            Some((_, n)) => n.drawing.clone(),
            // It had nothing to draw with.
            None => {
                let drawing = Id::new("d");
                self.push(Edit::Drawing(drawing.clone(), Some(Arc::default())));
                Some(drawing)
            }
        };
        let at = parts.iter().find(|p| p.2.kind == STROKE).or(parts.iter().find(|p| p.2.drawing.is_some())).map_or(0, |p| p.0);
        let drawn_at = |found: &dyn Fn(&str) -> bool| -> std::vec::IntoIter<usize> { parts.iter().filter(|p| p.2.drawing.is_some() && found(&p.2.kind)).map(|p| p.0).collect::<Vec<_>>().into_iter() };
        let at = match &*node.kind {
            // One without a picture isn't in front of or behind anything.
            _ if !shows => drawn_at(&|_| true).max().unwrap_or(at) + 1,
            STROKE => drawn_at(&|_| true).min().unwrap_or(at),
            FILL => drawn_at(&|kind| kind != BITMAP && kind != DRAWING_PEG).max().map_or(at, |i| i + 1),
            BITMAP => drawn_at(&|_| true).max().unwrap_or(at) + 1,
            _ => (at + 1).min(record.nodes.len()),
        };
        node.drawing = drawing;
        let id = Id::new("n");
        self.push(Edit::Node(id.clone(), Some(Arc::new(node))));
        self.edit_group(group, |g| g.nodes.insert(at, id.clone()))?;
        if new {
            let blocks: Vec<Id> = self.scene.blocks.iter().filter(|(_, b)| b.places == places).map(|(id, _)| id.clone()).collect();
            for block in blocks {
                self.add_cel(&block, 0)?;
            }
        }
        if let Some(stroke) = brush {
            let what = needs(&self.scene.nodes[&id].kind);
            self.wire_output(&stroke, what, &id, what, false);
        }
        if let Some(composite) = self.composite(group) {
            if shows {
                self.wire_once(&id, &composite, IMAGE, true);
            } else if self.scene.nodes[&id].kind == DRAWING_PEG {
                self.wire_output(&id, PEGS, &composite, PEGS, false);
            }
        }
        Ok(Some(id))
    }

    /// The parts that a layer adds to a new drawing, or leaves out.
    pub(super) fn own_parts(&mut self, group: &Id, layer: &Layer) -> Result<()> {
        for part in &layer.parts {
            let (shows, (kind, own)) = (makes_picture(&self.scene, part), split_part(part));
            self.add_part(group, Node { own: own.map(String::from), ..Node::new(kind) }, shows)?;
        }
        let nodes: Vec<Id> = self.scene.nodes_in(group).into_iter().cloned().collect();
        for id in nodes.iter().filter(|_| !layer.without.is_empty()) {
            if self.scene.nodes.get(id).is_some_and(|n| n.drawing.is_some() && layer.without.contains(&n.part())) {
                let home = self.scene.group_of(id).unwrap_or(group).clone();
                self.edit_group(&home, |g| g.nodes.retain(|n| n != id))?;
                self.unwire(|w| w.from == *id || w.to == *id);
                self.push(Edit::Node(id.clone(), None));
            }
        }
        Ok(())
    }
}

/// A name for art that nothing in some drawings has or had. It counts nodes of the
/// same type: `fill2`, `fill3` and so on. See [`Node::number`].
fn next_own(scene: &Scene, drawings: &BTreeSet<&Id>, kind: &str) -> String {
    let kind = kind.rsplit('.').next().unwrap_or(kind);
    let here = |id: &Id| scene.drawings_for(id).iter().any(|d| drawings.contains(d));
    let mut used: BTreeSet<&str> = scene.nodes.iter().filter(|(_, n)| n.own.is_some()).filter(|(id, _)| here(id)).filter_map(|(_, n)| n.own.as_deref()).collect();
    let parts = scene.layers.iter().filter(|(id, _)| scene.placed_on(id).iter().any(|p| scene.drawing_of(p).is_some_and(|d| drawings.contains(d))));
    used.extend(parts.flat_map(|(_, l)| &l.parts).filter_map(|p| split_part(p).1));
    // What was drawn with a node that is gone doesn't come back with another.
    let cels = drawings.iter().filter_map(|d| scene.drawings.get(*d)).flat_map(|d| &d.cels);
    used.extend(cels.filter_map(|c| scene.cels.get(c)?.art.as_ref()).flat_map(|a| a.more.keys()).map(String::as_str));
    (2..).map(|n: u32| format!("{kind}{n}")).find(|n| !used.contains(n.as_str())).unwrap_or_default()
}

/// What a new node of a type on a layer has as [`Node::own`]: nothing if some
/// drawing there can still get the first one of that type.
pub fn own_for(scene: &Scene, layer: &Id, kind: &str) -> Option<String> {
    let placed = scene.placed_on(layer);
    let has = |g: &&Id| scene.nodes_in(g).into_iter().any(|n| scene.nodes.get(n).is_some_and(|n| n.part() == kind));
    let full = if placed.is_empty() { new_parts(scene, layer).iter().any(|p| p == kind) } else { placed.iter().all(has) };
    let drawings: BTreeSet<&Id> = placed.iter().filter_map(|p| scene.drawing_of(p)).collect();
    full.then(|| next_own(scene, &drawings, kind))
}

/// The nodes with a drawing that new drawings on a layer have. See [`Node::part`].
pub fn new_parts(scene: &Scene, layer: &Id) -> Vec<String> {
    let Some(layer) = scene.layers.get(layer) else { return vec![] };
    if let Some(kind) = &layer.node {
        return vec![kind.clone()];
    }
    let preset = super::drawing_preset(scene, layer.preset.as_ref());
    let own = preset.groups[&preset.root].nodes.iter().filter_map(|n| preset.nodes.get(n)).filter(|n| n.drawing.is_some()).map(|n| n.part());
    let mut all: Vec<String> = own.chain(layer.parts.iter().cloned()).filter(|k| !layer.without.contains(k)).collect();
    let mut seen = BTreeSet::new();
    all.retain(|k| seen.insert(k.clone()));
    all
}

/// Adds a node to one drawing, given by its group or one in it. If it has a node of
/// that type, the new one gets art of its own. `shows` is whether it makes a
/// picture. Returns the node.
pub fn add_part(scene: &Scene, group: &Id, mut node: Node, shows: bool) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let places = scene.placed_with(group).ok_or(Refused::NotADrawing)?;
    if scene.nodes_in(places).into_iter().any(|n| scene.nodes.get(n).is_some_and(|n| n.part() == node.part())) {
        node.own = Some(next_own(scene, &scene.drawing_of(places).into_iter().collect(), &node.kind));
    }
    let id = b.add_part(group, node, shows)?.ok_or(Refused::NotHere)?;
    Ok((b.done("Add node"), id))
}

/// Adds a node that decides which cels a drawing shows, given what its block
/// places or a group in that. Returns the node.
pub fn add_timing(scene: &Scene, group: &Id, node: Node) -> Result<(Transaction, Id)> {
    let places = scene.placed_with(group).unwrap_or(group);
    let all = if scene.nodes.contains_key(places) { vec![places] } else { scene.nodes_in(places) };
    let drawn = |kind: Option<&str>| all.iter().copied().find(|n| scene.nodes.get(n).is_some_and(|n| n.drawing.is_some() && kind.is_none_or(|k| n.kind == k)));
    let to = drawn(Some(STROKE)).or(drawn(None)).ok_or(Refused::NotADrawing)?;
    let group = &if scene.groups.contains_key(group) { group.clone() } else { parent(scene, group).ok_or(Refused::NotHere)? };
    let mut b = Builder::new(scene);
    let id = Id::new("n");
    b.push(Edit::Node(id.clone(), Some(Arc::new(node))));
    b.edit_group(group, |g| g.nodes.push(id.clone()))?;
    b.unwire(|w| w.to == *to && w.socket == TIMING);
    b.wire_output(&id, TIMING, to, TIMING, false);
    Ok((b.done("Add node"), id))
}

/// Adds a layer with a new drawing that has a node: a part of drawings, or one that
/// decides which cels show. For a part, `shows` is whether it makes a picture. The
/// drawings to come on the layer have it, too. Returns the layer and the node.
pub fn add_drawing_with(scene: &Scene, parent: &Id, name: &str, frame: i32, node: Node, shows: Option<bool>) -> Result<(Transaction, [Id; 2])> {
    let (first, layer) = super::add_drawing_layer(scene, parent, name, frame)?;
    let mut found = None;
    let all = first.then(scene, |s| {
        let group = s.placed_on(&layer).first().map(|g| (*g).clone()).ok_or(Refused::NotADrawing)?;
        let Some(shows) = shows else {
            let (t, id) = add_timing(s, &group, node)?;
            found = Some(id);
            return Ok(t);
        };
        let t = add_part_to_layer(s, &layer, &node, shows)?;
        let after = s.with(&t);
        found = after.groups.get(&group).and_then(|g| g.nodes.iter().find(|n| after.nodes.get(n).is_some_and(|n| n.part() == node.part()))).cloned();
        Ok(t)
    })?;
    Ok((Transaction { label: "Add drawing".into(), ..all }, [layer, found.ok_or(Refused::NotHere)?]))
}

/// Adds a layer with a drawing that is only a node, such as a Brush, without a
/// group around it. Later drawings on the layer are the same. Returns the layer
/// and the node.
pub fn add_drawn_node(scene: &Scene, parent: &Id, name: &str, frame: i32, node: Node) -> Result<(Transaction, [Id; 2])> {
    let mut b = Builder::new(scene);
    let layer = Id::new("l");
    b.push(Edit::Layer(layer.clone(), Some(Arc::new(Layer { node: Some(node.kind.clone()), ..Layer::new(name) }))));
    b.add_row(parent, &layer)?;
    let id = b.add_single(&layer, node, frame)?.1;
    Ok((b.done("Add node"), [layer, id]))
}

/// The same on a layer that has nothing yet. Returns the node.
pub fn draw_on_layer(scene: &Scene, layer: &Id, frame: i32, node: Node) -> Result<(Transaction, Id)> {
    if !get(&scene.layers, layer)?.blocks.is_empty() {
        return Err(Refused::Overlap);
    }
    let mut b = Builder::new(scene);
    b.edit_layer(layer, |l| l.node = Some(node.kind.clone()))?;
    let id = b.add_single(layer, node, frame)?.1;
    Ok((b.done("Add node"), id))
}

impl Builder {
    /// Makes a node that is on a layer by itself give up its own drawings, so that it
    /// can use those of a node that it gets its timing from. It leaves the timeline.
    /// Nothing that was drawn is lost: then this is refused.
    pub(super) fn follow_instead(&mut self, id: &Id) -> Result<()> {
        let scene = self.scene.clone();
        let Some((layer, drawing)) = scene.layer_of(id).zip(scene.nodes.get(id).and_then(|n| n.drawing.as_ref())) else { return Ok(()) };
        let cels = scene.drawings.get(drawing).into_iter().flat_map(|d| &d.cels).filter_map(|c| scene.cels.get(c));
        // The art of a missing file isn't known, so it counts as something.
        if cels.into_iter().any(|c| c.art.as_ref() != Some(&Art::default())) {
            return Err(Refused::OwnDrawings);
        }
        let home = parent(&scene, id).ok_or(Refused::NotHere)?;
        let mine: Vec<Id> = scene.layers[layer].blocks.iter().filter(|b| scene.blocks.get(b).is_some_and(|b| b.places == *id)).cloned().collect();
        self.edit_layer(layer, |l| l.blocks.retain(|b| !mine.contains(b)))?;
        mine.into_iter().for_each(|b| self.push(Edit::Block(b, None)));
        let left = &self.scene.layers[layer];
        if left.blocks.is_empty() && left.sounds.is_empty() {
            self.edit_group(&home, |g| g.rows.retain(|r| r != layer))?;
            self.push(Edit::Layer(layer.clone(), None));
        }
        self.edit_group(&home, |g| g.nodes.push(id.clone()))?;
        self.edit_node(id, |n| (n.drawing, n.own, n.always_active) = (None, Some(Id::new("a").to_string()), Some(true)))
    }

    /// Adds a block with a node that has a new drawing. Returns both.
    pub(super) fn add_single(&mut self, layer: &Id, mut node: Node, frame: i32) -> Result<(Id, Id)> {
        let (id, drawing, block) = (Id::new("n"), Id::new("d"), Id::new("b"));
        self.push(Edit::Drawing(drawing.clone(), Some(Arc::default())));
        node.drawing = Some(drawing);
        self.push(Edit::Node(id.clone(), Some(Arc::new(node))));
        self.push(Edit::Block(block.clone(), Some(Arc::new(Block::new(id.clone(), frame, 1)))));
        self.edit_layer(layer, |l| l.blocks.push(block.clone()))?;
        self.wire_new(&id, layer, frame)?;
        self.add_cel(&block, 0)?;
        Ok((block, id))
    }
}

/// Adds a node to the graph of a group that gets its timing from the Brush nodes on
/// a layer there. `shows` is whether it makes a picture. Returns the node.
pub fn add_follower(scene: &Scene, layer: &Id, mut node: Node, shows: bool) -> Result<(Transaction, Id)> {
    let home = parent(scene, layer).ok_or(Refused::NotHere)?;
    node.own.get_or_insert_with(|| Id::new("a").to_string());
    let what = needs(&node.kind);
    let (first, id) = super::add_graph_node(scene, &home, node, None)?;
    let mut b = Builder::new(scene);
    first.edits.into_iter().for_each(|e| b.push(e));
    for from in scene.placed_on(layer) {
        b.wire_output(from, what, &id, what, false);
    }
    if shows {
        b.restore_automatic(&id);
    }
    Ok((b.done("Add node"), id))
}

/// Adds a type of node to every drawing on a layer, and to the ones that will be
/// made there.
pub fn add_part_to_layer(scene: &Scene, layer: &Id, node: &Node, shows: bool) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let mut record = get(&scene.layers, layer)?;
    let groups: BTreeSet<&Id> = record.blocks.iter().filter_map(|b| Some(&scene.blocks.get(b)?.places)).collect();
    if groups.iter().any(|g| !scene.groups.contains_key(g)) {
        return Err(Refused::NotADrawing);
    }
    for group in groups.into_iter().filter(|g| scene.groups.contains_key(g)) {
        b.add_part(group, node.clone(), shows)?;
    }
    if !new_parts(scene, layer).contains(&node.part()) {
        record.without.retain(|k| *k != node.part());
        // It may be part of the preset, and was only left out.
        b.push(Edit::Layer(layer.clone(), Some(Arc::new(record.clone()))));
        if !new_parts(&b.scene, layer).contains(&node.part()) {
            record.parts.push(node.part());
        }
        b.push(Edit::Layer(layer.clone(), Some(Arc::new(record))));
    }
    Ok(b.done("Add to drawings"))
}

/// Removes a type of node from every drawing on a layer, and from the ones that
/// will be made there. What was drawn with it stays in the drawings, and is back
/// if the node is.
pub fn remove_part_from_layer(scene: &Scene, layer: &Id, kind: &str) -> Result<Transaction> {
    let mut record = get(&scene.layers, layer)?;
    let groups = record.blocks.iter().filter_map(|b| Some(&scene.blocks.get(b)?.places));
    let nodes: BTreeSet<Id> = groups.flat_map(|g| scene.nodes_in(g)).filter(|n| scene.nodes.get(n).is_some_and(|n| n.part() == kind && n.drawing.is_some())).cloned().collect();
    let nodes: Vec<Id> = nodes.into_iter().collect();
    let first = if nodes.is_empty() { Transaction::new("", vec![]) } else { super::remove_items(scene, &nodes, false)? };
    let preset = super::drawing_preset(scene, record.preset.as_ref());
    record.parts.retain(|p| p != kind);
    if !record.without.iter().any(|p| p == kind) && preset.nodes.values().any(|n| n.part() == kind && n.drawing.is_some()) {
        record.without.push(kind.into());
    }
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
