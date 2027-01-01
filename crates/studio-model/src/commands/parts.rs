//! Nodes that show part of a drawing, the onion skin, and frame rates.

use super::{BITMAP, Builder, Refused, Result, get, parent};
use crate::edit::{Edit, Transaction};
use crate::record::*;
use crate::scene::{Marker, Scene, SceneInfo};
use crate::{Id, ValueType};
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
/// The setting of a Brush node that says that its strokes are only a sketch.
pub const SKETCH: &str = "sketch";

/// The name of the output with a drawing's pegs, and of a composite's input for
/// them. Anything else that they go to saves which peg it uses, and of which layer.
pub const PEGS: &str = "pegs";

/// What a part of a drawing gets from the Brush node: its timing if it has an input
/// for that, or else its strokes. Nothing if it takes neither.
fn needs(scene: &Scene, kind: &str) -> Option<&'static str> {
    match scene.catalog.newest(kind) {
        Some(info) => [(TIMING, ValueType::Timing), (STROKES, ValueType::Shapes)].into_iter().find(|(name, of)| info.input(name) == Some(*of)).map(|n| n.0),
        None => Some(if FOLLOWERS.contains(&kind) { TIMING } else { STROKES }),
    }
}

/// The types that got the timing of a drawing when that became an output of the
/// Brush node. This is for old scenes, so nothing new belongs here.
const FOLLOWERS: [&str; 4] = [STROKE, FILL, DRAWING_PEG, BITMAP];

/// Before the Brush node had an output for its timing, the other parts of a
/// drawing were connected to its strokes. This says whether a wire is one of
/// those, given the types of the nodes at its ends.
pub(crate) fn is_old_timing(wire: &Wire, from: &str, to: &str) -> bool {
    wire.output == STROKES && wire.socket == STROKES && from == STROKE && FOLLOWERS.contains(&to)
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
    pub(super) fn add_part(&mut self, group: &Id, mut node: Node) -> Result<Option<Id>> {
        let record = get(&self.scene.groups, group)?;
        let shows = self.scene.makes_picture(&node.kind);
        let parts: Vec<(usize, Id, Arc<Node>)> = record.nodes.iter().enumerate().filter_map(|(i, n)| Some((i, n.clone(), self.scene.nodes.get(n)?.clone()))).collect();
        let places = self.scene.whole(group).clone();
        let all: Vec<(Id, Arc<Node>)> = self.scene.nodes_in(&places).into_iter().filter_map(|n| Some((n.clone(), self.scene.nodes.get(n)?.clone()))).filter(|n| n.1.drawing.is_some()).collect();
        if all.iter().any(|(_, n)| n.part() == node.part()) {
            return Ok(None);
        }
        let times = |n: &Node| self.scene.gives_timing(&n.kind);
        let brush = all.iter().find(|(_, n)| times(n) && n.own.is_none()).or(all.iter().find(|(_, n)| times(n))).map(|n| n.0.clone());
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
            if blocks.is_empty() && self.scene.group_of(&places).is_some() {
                self.start_free(&places, &self.scene.groups[&places].name.clone())?;
            }
            for block in blocks {
                self.add_cel(&block, 0)?;
            }
        }
        if let Some((stroke, what)) = brush.zip(needs(&self.scene, &self.scene.nodes[&id].kind)) {
            self.wire_output(&stroke, what, &id, what, false);
        }
        if let Some(composite) = self.composite(group) {
            if shows {
                self.wire_once(&id, &composite, IMAGE, true);
            } else if self.scene.has_drawing_pegs(&self.scene.nodes[&id].kind) {
                self.wire_output(&id, PEGS, &composite, PEGS, false);
            }
        }
        if self.scene.nodes[&id].is_sketch() {
            self.sketch_behind(&id)?;
        }
        Ok(Some(id))
    }

    /// Puts a sketch right behind the last lines of its drawing, if it was in front.
    pub(super) fn sketch_behind(&mut self, id: &Id) -> Result<()> {
        let Some(group) = parent(&self.scene, id) else { return Ok(()) };
        let nodes = &get(&self.scene.groups, &group)?.nodes;
        let lines = |n: &Id| self.scene.nodes.get(n).is_some_and(|n| n.kind == STROKE && n.drawing.is_some() && !n.is_sketch());
        let (now, last) = (nodes.iter().position(|n| n == id), nodes.iter().rposition(lines));
        if let Some((now, last)) = now.zip(last).filter(|(now, last)| now < last) {
            self.edit_group(&group, |g| {
                let id = g.nodes.remove(now);
                g.nodes.insert(last, id);
            })?;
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
    // What was drawn with a node that is gone doesn't come back with another.
    let cels = drawings.iter().filter_map(|d| scene.drawings.get(*d)).flat_map(|d| &d.cels);
    used.extend(cels.filter_map(|c| scene.cels.get(c)?.art.as_ref()).flat_map(|a| a.more.keys()).map(String::as_str));
    (2..).map(|n: u32| format!("{kind}{n}")).find(|n| !used.contains(n.as_str())).unwrap_or_default()
}

/// The nodes with a drawing that new drawings on a layer have. See [`Node::part`].
pub fn new_parts(scene: &Scene, layer: &Id) -> Vec<String> {
    next_nodes(scene, layer).iter().map(Node::part).collect()
}

/// The same with their settings. Only their IDs aren't known yet.
pub fn next_nodes(scene: &Scene, id: &Id) -> Vec<Node> {
    let Some(layer) = scene.layers.get(id) else { return vec![] };
    if let Some(kind) = &layer.node {
        // They are set up like the last one that is there.
        let like = scene.placed_on(id).into_iter().rev().filter_map(|n| scene.nodes.get(n)).find(|n| n.kind == *kind);
        return vec![like.map_or_else(|| Node::new(kind), |n| Node::clone(n))];
    }
    let preset = super::drawing_preset(scene, layer.preset.as_ref());
    let own = preset.groups[&preset.root].nodes.iter().filter_map(|n| preset.nodes.get(n)).filter(|n| n.drawing.is_some());
    let mut seen = BTreeSet::new();
    own.filter(|n| seen.insert(n.part())).cloned().collect()
}

/// Adds a node to one drawing, given by its group or one in it. If it has a node of
/// that type, the new one gets art of its own. Returns the node.
pub fn add_part(scene: &Scene, group: &Id, mut node: Node) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let places = scene.whole(group);
    if scene.nodes_in(places).into_iter().any(|n| scene.nodes.get(n).is_some_and(|n| n.part() == node.part())) {
        node.own = Some(next_own(scene, &scene.drawing_of(places).into_iter().collect(), &node.kind));
    }
    let id = b.add_part(group, node)?.ok_or(Refused::NotHere)?;
    Ok((b.done("Add node"), id))
}

/// Adds a node that decides which cels a drawing shows, given what its block
/// places or a group in that. Returns the node.
pub fn add_timing(scene: &Scene, group: &Id, node: Node) -> Result<(Transaction, Id)> {
    let places = scene.whole(group);
    let all = if scene.nodes.contains_key(places) { vec![places] } else { scene.nodes_in(places) };
    let drawn = |times: bool| all.iter().copied().find(|n| scene.nodes.get(n).is_some_and(|n| n.drawing.is_some() && (!times || scene.gives_timing(&n.kind))));
    let to = drawn(true).or(drawn(false)).ok_or(Refused::NotADrawing)?;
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
/// decides which cels show.
/// Returns the layer and the node.
pub fn add_drawing_with(scene: &Scene, parent: &Id, name: &str, frame: i32, node: Node) -> Result<(Transaction, [Id; 2])> {
    let (first, layer) = super::add_drawing_layer(scene, parent, name, frame)?;
    let mut found = None;
    let all = first.then(scene, |s| {
        let group = s.placed_on(&layer).first().map(|g| (*g).clone()).ok_or(Refused::NotADrawing)?;
        let part = s.catalog.newest(&node.kind).map_or(node.timings().is_empty(), |i| i.in_drawing);
        if !part {
            let (t, id) = add_timing(s, &group, node)?;
            found = Some(id);
            return Ok(t);
        }
        // The preset may have it.
        found = s.nodes_in(&group).into_iter().find(|n| s.nodes[*n].part() == node.part()).cloned();
        if found.is_some() {
            return Ok(Transaction::new("", vec![]));
        }
        let (t, id) = add_part(s, &group, node)?;
        found = Some(id);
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
        // A part of a drawing group already goes by the others.
        let Some(drawing) = scene.nodes.get(id).and_then(|n| n.drawing.as_ref()).filter(|_| scene.whole(id) == id) else { return Ok(()) };
        let cels = scene.drawings.get(drawing).into_iter().flat_map(|d| &d.cels).filter_map(|c| scene.cels.get(c));
        // The art of a missing file isn't known, so it counts as something.
        if cels.into_iter().any(|c| c.art.as_ref() != Some(&Art::default())) {
            return Err(Refused::OwnDrawings);
        }
        let home = parent(&scene, id).ok_or(Refused::NotHere)?;
        if let Some(layer) = scene.layer_of(id) {
            let mine: Vec<Id> = scene.layers[layer].blocks.iter().filter(|b| scene.blocks.get(b).is_some_and(|b| b.places == *id)).cloned().collect();
            self.edit_layer(layer, |l| l.blocks.retain(|b| !mine.contains(b)))?;
            mine.into_iter().for_each(|b| self.push(Edit::Block(b, None)));
            let left = &self.scene.layers[layer];
            if left.blocks.is_empty() && left.sounds.is_empty() {
                self.edit_group(&home, |g| g.rows.retain(|r| r != layer))?;
                self.push(Edit::Layer(layer.clone(), None));
            }
            self.edit_group(&home, |g| g.nodes.push(id.clone()))?;
        }
        self.edit_node(id, |n| (n.drawing, n.own, n.always_active) = (None, Some(Id::new("a").to_string()), Some(true)))
    }

    /// Adds a block with a node that has a new drawing. Returns both.
    pub(super) fn add_single(&mut self, layer: &Id, mut node: Node, frame: i32) -> Result<(Id, Id)> {
        let (id, drawing, block) = (Id::new("n"), Id::new("d"), Id::new("b"));
        self.push(Edit::Drawing(drawing.clone(), Some(Arc::default())));
        node.drawing = Some(drawing);
        self.push(Edit::Node(id.clone(), Some(Arc::new(node))));
        let frame = self.scene.frame_on(layer, frame);
        self.push(Edit::Block(block.clone(), Some(Arc::new(Block::new(id.clone(), frame, 1)))));
        self.edit_layer(layer, |l| l.blocks.push(block.clone()))?;
        self.wire_new(&id, layer, frame)?;
        self.add_cel(&block, 0)?;
        Ok((block, id))
    }
}

/// Adds a node to the graph of a group that gets its timing from the Brush nodes on
/// a layer there. Returns the node.
pub fn add_follower(scene: &Scene, layer: &Id, mut node: Node) -> Result<(Transaction, Id)> {
    let home = parent(scene, layer).ok_or(Refused::NotHere)?;
    node.own.get_or_insert_with(|| Id::new("a").to_string());
    let (what, shows) = (needs(scene, &node.kind).ok_or(Refused::NotHere)?, scene.makes_picture(&node.kind));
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

/// The layers in a row, which is a layer itself or a group, however deep.
pub fn layers_in(scene: &Scene, row: &Id) -> Vec<Id> {
    let (mut out, mut seen, mut stack) = (vec![], BTreeSet::new(), vec![row]);
    while let Some(id) = stack.pop().filter(|_| seen.len() < 100_000) {
        if !seen.insert(id) {
            continue;
        }
        if scene.layers.contains_key(id) {
            out.push(id.clone());
        }
        // Also those in the groups on a layer.
        let placed = scene.placed_on(id).into_iter().filter(|p| scene.groups.contains_key(*p));
        stack.extend([id].into_iter().chain(placed).filter_map(|id| scene.groups.get(id)).flat_map(|g| g.rows.iter().rev()));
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

/// Replaces the markers of the onion skin that stay on a frame. Those with a
/// negative frame are left out.
pub fn set_onion_markers(scene: &Scene, mut markers: Vec<Marker>) -> Transaction {
    markers.retain(|m| m.at >= 0);
    markers.sort_by_key(|m| m.at);
    markers.dedup_by_key(|m| m.at);
    let mut info = SceneInfo::clone(&scene.info);
    info.set_onion_markers(&markers);
    Transaction::new("Change onion skin markers", vec![Edit::Info(Arc::new(info))])
}

/// Makes the onion skin always show the picture on a frame, or stops that. A
/// picture that stays for more frames has one marker, on its first frame.
pub fn toggle_onion_marker(scene: &Scene, frame: i32) -> Transaction {
    let picture = scene.shown_frame(frame);
    let mut markers = scene.info.onion_markers();
    let count = markers.len();
    // There can be more than one, if the frame rate changed since.
    markers.retain(|m| scene.shown_frame(m.at) != picture);
    if markers.len() == count {
        markers.push(Marker::new(picture));
    }
    set_onion_markers(scene, markers)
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
