//! What is in front of what. The rows of the timeline decide it, unless someone
//! gave a composite an order of its own.

use crate::json;
use crate::record::*;
use crate::scene::Scene;
use crate::Id;
use crate::commands::holds_rows;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Every row and node in timeline order, front to back.
pub fn timeline_order(scene: &Scene) -> BTreeMap<&Id, usize> {
    let mut order = BTreeMap::new();
    let mut stack = scene.groups.get_key_value(&Id::root()).map(|(id, _)| id).into_iter().collect::<Vec<_>>();
    while let Some(id) = stack.pop() {
        let next = order.len();
        if order.insert(id, next).is_some() {
            continue;
        }
        if let Some(group) = scene.groups.get(id) {
            // Drawings that are only in the graph are in front, and other nodes behind.
            // In a drawing, the nodes have their own order.
            let outer = holds_rows(scene, id);
            let front = |n: &&Id| outer && (scene.groups.contains_key(*n) || scene.nodes.get(*n).is_some_and(|n| n.drawing.is_some()));
            let (front, rest): (Vec<&Id>, Vec<&Id>) = group.nodes.iter().partition(front);
            stack.extend(front.into_iter().chain(&group.rows).chain(rest).rev().filter(|i| !order.contains_key(i)));
        } else if let Some(layer) = scene.layers.get(id) {
            // The parts of a drawing also have an order.
            let blocks = layer.blocks.iter().filter_map(|b| scene.blocks.get(b));
            stack.extend(blocks.map(|b| &b.places).filter(|i| !order.contains_key(i)));
        }
    }
    order
}

/// Where something comes among other inputs. What is on a layer goes by the timeline. A node
/// without a row takes the place of whatever feeds it, so adding an effect
/// doesn't move a layer behind the others. A group goes where the front thing
/// it shows is, which may not be its first row.
fn place_in_order<'a>(
    id: &'a Id,
    scene: &Scene,
    order: &BTreeMap<&Id, usize>,
    inputs: &BTreeMap<&'a Id, Vec<&'a Id>>,
    layers: &BTreeMap<&'a Id, &'a Id>,
    known: &mut BTreeMap<&'a Id, usize>,
) -> usize {
    if let Some(place) = known.get(id) {
        return *place;
    }
    let own = order.get(id).copied().unwrap_or(usize::MAX);
    // Also ends the search if there is a loop.
    known.insert(id, own);
    if layers.contains_key(id) {
        return own;
    }
    let group = scene.groups.get(id);
    let counts = |from: &&&Id| match group {
        Some(group) => group.rows.contains(layers.get(**from).unwrap_or(*from)) || group.nodes.contains(**from),
        None => scene.nodes.contains_key(id),
    };
    let feeding = inputs.get(id).into_iter().flatten().filter(counts);
    let place = feeding.map(|id| place_in_order(id, scene, order, inputs, layers, known)).min().unwrap_or(own);
    known.insert(id, place);
    place
}

/// The layer of everything that has a block.
pub fn layers(scene: &Scene) -> BTreeMap<&Id, &Id> {
    let on = |(id, layer): (_, &Arc<Layer>)| layer.blocks.iter().filter_map(|b| scene.blocks.get(b)).map(|b| (&b.places, id)).collect::<Vec<_>>();
    // The first one counts, as in `Scene::layer_of`.
    scene.layers.iter().rev().flat_map(on).collect()
}

/// The setting of a composite that has an order of its own.
pub const ORDER: &str = "order";

/// The order that someone gave the inputs of a composite, where the timeline
/// can't say it.
pub fn chosen(node: &Node) -> Vec<Id> {
    let saved = node.params.iter().find(|(key, _)| key == ORDER);
    saved.and_then(|(_, v)| json::list(v, |id| id.as_id()).ok()).unwrap_or_default()
}

/// Puts things into an order that was chosen. Whatever isn't part of that stays
/// behind everything that it is behind otherwise.
fn arranged<'a>(from: &[&'a Id], chosen: &[Id]) -> Vec<&'a Id> {
    let mut out: Vec<&Id> = chosen.iter().filter_map(|c| from.iter().find(|f| **f == c).copied()).collect();
    for (i, id) in from.iter().enumerate().filter(|(_, f)| !chosen.contains(f)) {
        let after = out.iter().rposition(|o| from[..i].contains(o));
        out.insert(after.map_or(0, |a| a + 1), id);
    }
    out
}

/// What feeds each thing, front to back as far as the order goes. Depth isn't
/// included, since it can depend on the frame.
pub fn inputs(scene: &Scene) -> BTreeMap<&Id, Vec<&Id>> {
    let (order, layers) = (timeline_order(scene), layers(scene));
    let mut inputs: BTreeMap<&Id, Vec<&Id>> = BTreeMap::new();
    for wire in scene.wires.values().filter(|w| w.is_image()) {
        inputs.entry(&wire.to).or_default().push(&wire.from);
    }
    let mut places = BTreeMap::new();
    for id in inputs.values().flatten().copied().collect::<Vec<_>>() {
        place_in_order(id, scene, &order, &inputs, &layers, &mut places);
    }
    for (to, from) in &mut inputs {
        from.sort_by_key(|id| (places[id], order.get(id).copied(), *id));
        let chosen = scene.nodes.get(*to).map_or(vec![], |n| chosen(n));
        if !chosen.is_empty() {
            *from = arranged(from, &chosen);
        }
    }
    inputs
}
