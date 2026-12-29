//! Changes made on the timeline: blocks, rows and keyframes.

use super::{Builder, Refused, Result, get, next_name, parent};
use crate::edit::{Edit, Transaction};
use crate::json::Value;
use crate::keys::{Ease, Key, write_list};
use crate::record::*;
use crate::scene::Scene;
use crate::Id;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Where to put a row.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// Just above another row, so in front of it.
    Above(Id),
    Below(Id),
    /// At the top of a group.
    Into(Id),
}

/// What the blocks of a layer have in common. A layer can't hold both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Drawings,
    Effects,
}

pub fn layer_holds(scene: &Scene, layer: &Id) -> Option<Holds> {
    let blocks = scene.layers.get(layer)?.blocks.iter();
    blocks.filter_map(|b| scene.blocks.get(b)).map(|b| holds(scene, b)).next()
}

/// The layers that have blocks with something.
pub fn layers_with(scene: &Scene, places: &Id) -> Vec<Id> {
    let has = |l: &Layer| l.blocks.iter().filter_map(|b| scene.blocks.get(b)).any(|b| b.places == *places);
    scene.layers.iter().filter(|(_, l)| has(l)).map(|(id, _)| id.clone()).collect()
}

fn holds(scene: &Scene, block: &Block) -> Holds {
    if scene.drawing_of(&block.places).is_some() || scene.groups.contains_key(&block.places) { Holds::Drawings } else { Holds::Effects }
}

impl Builder {
    fn set_block(&mut self, id: &Id, block: Block) {
        self.push(Edit::Block(id.clone(), Some(Arc::new(block))));
    }

    pub(super) fn edit_layer(&mut self, id: &Id, change: impl FnOnce(&mut Layer)) -> Result<()> {
        let mut layer = get(&self.scene.layers, id)?;
        change(&mut layer);
        self.push(Edit::Layer(id.clone(), Some(Arc::new(layer))));
        Ok(())
    }

    pub(super) fn edit_node(&mut self, id: &Id, change: impl FnOnce(&mut Node)) -> Result<()> {
        let mut node = get(&self.scene.nodes, id)?;
        change(&mut node);
        node.keys.retain(|_, keys| !keys.is_empty());
        self.push(Edit::Node(id.clone(), Some(Arc::new(node))));
        Ok(())
    }

    /// Takes a block off its layer, without deleting it.
    fn detach(&mut self, id: &Id) -> Result<()> {
        let on: Vec<Id> = self.scene.layers.iter().filter(|(_, l)| l.blocks.contains(id)).map(|(id, _)| id.clone()).collect();
        on.iter().try_for_each(|layer| self.edit_layer(layer, |l| l.blocks.retain(|b| b != id)))
    }

    /// Puts a block on a layer, if it fits.
    pub(super) fn attach(&mut self, id: &Id, mut block: Block, layer: &Id) -> Result<()> {
        if layer_holds(&self.scene, layer).is_some_and(|h| h != holds(&self.scene, &block)) {
            return Err(Refused::Mixed);
        }
        let others = get(&self.scene.layers, layer)?.blocks;
        if others.iter().filter_map(|b| self.scene.blocks.get(b)).any(|b| b.start < block.end() && block.start < b.end()) {
            return Err(Refused::Overlap);
        }
        // An effect is on one layer, so another one gets a copy.
        if holds(&self.scene, &block) == Holds::Effects && layers_with(&self.scene, &block.places).iter().any(|l| l != layer) {
            let node = get(&self.scene.nodes, &block.places)?;
            block.places = Id::new("n");
            self.push(Edit::Node(block.places.clone(), Some(Arc::new(node))));
        }
        self.set_block(id, block);
        self.edit_layer(layer, |l| l.blocks.push(id.clone()))
    }
}

/// Moves blocks to other frames, and to other layers.
pub fn move_blocks(scene: &Scene, moves: &[(Id, i32, Id)]) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    for (id, ..) in moves {
        b.detach(id)?;
    }
    for (id, start, layer) in moves {
        let block = get(&scene.blocks, id)?;
        b.attach(id, Block { start: *start, ..block }, layer)?;
    }
    Ok(b.done("Move blocks"))
}

/// Adds copies of blocks. They use the same nodes and cels as the originals,
/// which may have been deleted since. Returns the new blocks.
pub fn paste_blocks(scene: &Scene, blocks: &[(Block, Id)]) -> Result<(Transaction, Vec<Id>)> {
    let mut b = Builder::new(scene);
    let mut out = vec![];
    for (block, layer) in blocks {
        if !scene.nodes.contains_key(&block.places) && !scene.groups.contains_key(&block.places) {
            return Err(Refused::NotFound(block.places.clone()));
        }
        let id = Id::new("b");
        b.attach(&id, block.clone(), layer)?;
        out.push(id);
    }
    Ok((b.done("Copy blocks"), out))
}

/// Deletes blocks. Their nodes and cels stay, since other blocks may use them.
pub fn remove_blocks(scene: &Scene, ids: &[Id]) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    for id in ids {
        let block = get(&scene.blocks, id)?;
        let layer = scene.layers.iter().find(|(_, l)| l.blocks.contains(id)).map(|l| l.0);
        b.detach(id)?;
        b.push(Edit::Block(id.clone(), None));
        if let Some(layer) = layer {
            b.return_to_graph(&block, layer)?;
        }
    }
    Ok(b.done(if ids.len() > 1 { "Delete blocks" } else { "Delete block" }))
}

/// Drags the start of a block. What it shows stays on the same frames, except
/// for a looping block, which starts over.
pub fn trim_start(scene: &Scene, id: &Id, start: i32) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let mut block = get(&scene.blocks, id)?;
    let by = start.saturating_sub(block.start);
    if by >= block.visible_length {
        return Err(Refused::TooShort);
    }
    let layer = scene.layers.values().find(|l| l.blocks.contains(id)).ok_or_else(|| Refused::NotFound(id.clone()))?;
    let others = layer.blocks.iter().filter(|o| *o != id).filter_map(|o| scene.blocks.get(o));
    if others.into_iter().any(|o| o.start < block.end() && start < o.end()) {
        return Err(Refused::Overlap);
    }
    block.start = start;
    block.visible_length = block.visible_length.saturating_sub(by);
    if !block.looping {
        block.content_length = block.visible_length;
        block.cels.iter_mut().for_each(|(frame, _)| *frame = frame.saturating_sub(by));
        // The one that was showing holds from the new start.
        let first = block.cels.iter().rposition(|(frame, _)| *frame <= 0).unwrap_or(0);
        block.cels.drain(..first);
        if let Some(first) = block.cels.first_mut() {
            first.0 = 0;
        }
        // Copies share keyframes, so those can only move with a single block.
        let copies = scene.blocks.values().filter(|o| o.places == block.places).count();
        if copies == 1 && scene.nodes.get(&block.places).is_some_and(|n| !n.keys.is_empty()) {
            b.edit_node(&block.places, |n| n.keys.values_mut().flatten().for_each(|k| k.frame = k.frame.saturating_sub(by)))?;
        }
    }
    b.set_block(id, block);
    Ok(b.done("Trim block"))
}

/// Changes on which frame of a block a cel starts. It stays between its
/// neighbors.
pub fn move_cel(scene: &Scene, id: &Id, from: i32, to: i32) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let mut block = get(&scene.blocks, id)?;
    let i = block.cels.iter().position(|(frame, _)| *frame == from).filter(|i| *i > 0).ok_or(Refused::NotHere)?;
    let before = block.cels[i - 1].0;
    let after = block.cels.get(i + 1).map_or(block.content_length, |c| c.0);
    block.cels[i].0 = to.min(after - 1).max(before + 1);
    b.set_block(id, block);
    Ok(b.done("Move drawing"))
}

/// Takes the drawing that shows on a frame out of its block, and the one before
/// holds instead. The last one takes the block with it. The cel itself stays.
pub fn remove_cel(scene: &Scene, layer: &Id, frame: i32) -> Result<Transaction> {
    let active = scene.active_block(layer, frame).ok_or(Refused::NoBlock)?;
    if scene.timed_by(&active.block.places).is_some() {
        return Err(Refused::Timed);
    }
    let (start, _) = active.block.cel_at(active.local).ok_or(Refused::NotADrawing)?;
    let id = active.block_id;
    let mut block = active.block.clone();
    block.cels.retain(|(frame, _)| *frame != start);
    let Some(first) = block.cels.first_mut() else { return remove_blocks(scene, std::slice::from_ref(id)) };
    first.0 = 0;
    let mut b = Builder::new(scene);
    b.set_block(id, block);
    Ok(b.done("Remove drawing"))
}

/// Gives a block its own copies of what it shows, so that changing it leaves
/// other blocks alone.
pub fn make_unique(scene: &Scene, id: &Id) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let mut block = get(&scene.blocks, id)?;
    let old = block.places.clone();
    let mut names = BTreeMap::new();
    block.places = b.copy(&old, &mut names, false)?;
    for w in scene.wires.values().filter(|w| names.contains_key(&w.from) && names.contains_key(&w.to)) {
        b.rewire(w, &names);
    }
    if let Some(group) = scene.groups.get(&old) {
        let base = group.name.rsplit_once('-').map_or(group.name.as_str(), |(base, _)| base);
        let name = next_name(base, scene.groups.values().map(|g| g.name.as_str()));
        b.edit_group(&block.places, |g| g.name = name)?;
    }
    // Nodes that shared a drawing go on sharing the new one.
    let mut drawings: BTreeMap<Id, Id> = BTreeMap::new();
    let mut cels: BTreeMap<Id, Id> = BTreeMap::new();
    for new in names.values() {
        let Some(drawing) = scene_drawing(&b.scene, new) else { continue };
        if !drawings.contains_key(&drawing) {
            let mut record = get(&scene.drawings, &drawing)?;
            for cel in &mut record.cels {
                let copy = Id::new("c");
                let art = scene.cels.get(cel).cloned();
                // A cel that couldn't be read has nothing to copy.
                if art.as_ref().is_some_and(|c| c.art.is_none()) {
                    return Err(Refused::MissingArt);
                }
                b.push(Edit::Cel(copy.clone(), art));
                cels.insert(std::mem::replace(cel, copy.clone()), copy);
            }
            let copy = Id::new("d");
            b.push(Edit::Drawing(copy.clone(), Some(Arc::new(record))));
            drawings.insert(drawing.clone(), copy);
        }
        b.edit_node(new, |n| n.drawing = Some(drawings[&drawing].clone()))?;
    }
    for (_, cel) in &mut block.cels {
        *cel = cels.get(cel).cloned().ok_or_else(|| Refused::NotFound(cel.clone()))?;
    }
    b.set_block(id, block);
    Ok(b.done("Make unique"))
}

fn scene_drawing(scene: &Scene, node: &Id) -> Option<Id> {
    scene.nodes.get(node)?.drawing.clone()
}

/// Adds an effect to a layer, in the whole free space around a frame. Returns
/// the block.
pub fn add_effect(scene: &Scene, layer: &Id, node: Node, frame: i32) -> Result<(Transaction, Id)> {
    let blocks = get(&scene.layers, layer)?.blocks;
    let blocks = || blocks.iter().filter_map(|b| scene.blocks.get(b));
    let start = blocks().map(|b| b.end()).filter(|end| *end <= frame).max().unwrap_or(0).min(frame);
    let end = blocks().map(|b| b.start).filter(|s| *s > frame).min().unwrap_or(scene.info.length).max(frame.saturating_add(1));
    let mut b = Builder::new(scene);
    let (node_id, block_id) = (Id::new("n"), Id::new("b"));
    b.push(Edit::Node(node_id.clone(), Some(Arc::new(node))));
    b.attach(&block_id, Block::new(node_id, start, end - start), layer)?;
    Ok((b.done("Add effect"), block_id))
}

/// Moves a row to another place on the timeline, which changes what is in
/// front. In another group, it goes to that group's composite.
pub fn move_row(scene: &Scene, row: &Id, to: &Place) -> Result<Transaction> {
    let home = parent(scene, row).ok_or(Refused::NotHere)?;
    let (group, beside) = match to {
        Place::Into(group) => (group.clone(), None),
        Place::Above(other) | Place::Below(other) => (parent(scene, other).ok_or(Refused::NotHere)?, Some(other)),
    };
    // A group can't go into itself.
    let mut above = Some(group.clone());
    while let Some(id) = above {
        if id == *row {
            return Err(Refused::NotHere);
        }
        above = parent(scene, &id);
    }
    if beside == Some(row) {
        return Ok(Transaction::new("Move row", vec![]));
    }
    let mut b = Builder::new(scene);
    b.edit_group(&home, |g| g.rows.retain(|r| r != row))?;
    b.edit_group(&group, |g| {
        let at = beside.and_then(|o| g.rows.iter().position(|r| r == o)).unwrap_or(0);
        g.rows.insert(if matches!(to, Place::Below(_)) { at + 1 } else { at }, row.clone());
    })?;
    if group != home {
        b.unwire(|w| w.from == *row && w.automatic);
        if b.composite(&group).is_none() {
            b.add_composite(&group, false)?;
        }
        b.restore_automatic(row);
    }
    Ok(b.done("Move row"))
}

pub fn set_length(scene: &Scene, length: i32) -> Result<Transaction> {
    if length < 1 {
        return Err(Refused::TooShort);
    }
    let info = crate::scene::SceneInfo { length, ..crate::scene::SceneInfo::clone(&scene.info) };
    Ok(Transaction::new("Change length", vec![Edit::Info(Arc::new(info))]))
}

/// Puts a key at a frame, or changes the one that is there.
fn put(keys: &mut Vec<Key>, mut key: Key) {
    match keys.binary_search_by_key(&key.frame, |k| k.frame) {
        Ok(i) => (keys[i].value, keys[i].list) = (key.value, key.list),
        Err(i) => {
            // It goes on as the key before does.
            key.ease = i.checked_sub(1).map_or(Ease::default(), |i| keys[i].ease);
            keys.insert(i, key);
        }
    }
}

/// Changes a setting outside its keyframes.
fn set(node: &mut Node, name: &str, value: Value) {
    match node.params.iter_mut().find(|(key, _)| key == name) {
        Some((_, old)) => *old = value,
        None => node.params.push((name.to_string(), value)),
    }
}

/// Changes settings. One that is animated gets a key at `frame`, which is the
/// frame within the node's block. Without it, animated settings can't change.
pub fn set_values(scene: &Scene, node: &Id, values: &[(&str, f32)], frame: Option<i32>) -> Result<Transaction> {
    let keys = &get(&scene.nodes, node)?.keys;
    if frame.is_none() && values.iter().any(|(name, _)| keys.contains_key(*name)) {
        return Err(Refused::NotActive);
    }
    let mut b = Builder::new(scene);
    b.edit_node(node, |n| {
        for (name, value) in values {
            match (n.keys.get_mut(*name), frame) {
                (Some(keys), Some(frame)) => put(keys, Key::number(frame, *value, Ease::default())),
                _ => set(n, name, Value::float(*value)),
            }
        }
    })?;
    Ok(b.done("Change setting"))
}

/// Several changes to a node at once, as its tools and handles make them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeChange {
    /// Numbers to change. Animated ones get a keyframe.
    pub numbers: Vec<(String, f32)>,
    /// Lists of numbers that are animated as a whole. These get one as well.
    pub lists: Vec<(String, Arc<[f32]>)>,
    /// Other data to save on the node, or to remove.
    pub data: Vec<(String, Option<Value>)>,
    /// Numbers that go back to their defaults, with their keyframes. This
    /// happens first.
    pub reset: Vec<String>,
}

pub fn change_node(scene: &Scene, node: &Id, change: &NodeChange, frame: i32) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    b.edit_node(node, |n| {
        for name in &change.reset {
            n.keys.remove(name);
            n.params.retain(|(key, _)| key != name);
        }
        for (name, value) in &change.data {
            n.params.retain(|(key, _)| key != name);
            n.params.extend(value.clone().map(|v| (name.clone(), v)));
        }
        for (name, list) in &change.lists {
            match n.keys.get_mut(name) {
                Some(keys) => put(keys, Key::list(frame, list.clone(), Ease::default())),
                None => set(n, name, write_list(list)),
            }
        }
    })?;
    let numbers: Vec<(&str, f32)> = change.numbers.iter().map(|(name, n)| (name.as_str(), *n)).collect();
    b.done("Change effect").then(scene, |s| {
        let t = set_values(s, node, &numbers, Some(frame))?;
        Ok(Transaction { label: "Change effect".into(), ..t })
    })
}

/// Adds keyframes, which animates the settings that weren't yet.
pub fn add_keys(scene: &Scene, node: &Id, values: &[(&str, f32)], frame: i32) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    b.edit_node(node, |n| values.iter().for_each(|(name, value)| put(n.keys.entry(name.to_string()).or_default(), Key::number(frame, *value, Ease::default()))))?;
    Ok(b.done("Add keyframe"))
}

/// The same for a setting that is a list of numbers.
pub fn add_list_key(scene: &Scene, node: &Id, name: &str, list: &Arc<[f32]>, frame: i32) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    b.edit_node(node, |n| put(n.keys.entry(name.to_string()).or_default(), Key::list(frame, list.clone(), Ease::default())))?;
    Ok(b.done("Add keyframe"))
}

/// Removes the keys of nodes at some frames, for one setting or for all. A
/// setting without any keys left keeps the last value it had.
pub fn remove_keys(scene: &Scene, keys: &[(Id, i32)], setting: Option<&str>) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    for (node, frame) in keys {
        b.edit_node(node, |n| {
            for (name, keys) in n.keys.iter_mut().filter(|(name, _)| setting.is_none_or(|s| s == **name)) {
                let last = keys.iter().find(|k| k.frame == *frame).map(Key::saved);
                keys.retain(|k| k.frame != *frame);
                if let Some(value) = last.filter(|_| keys.is_empty()) {
                    n.params.retain(|(key, _)| key != name);
                    n.params.push((name.clone(), value));
                }
            }
        })?;
    }
    Ok(b.done("Delete keyframe"))
}

/// Moves or copies the keys at some frames. They replace any that are there.
pub fn move_keys(scene: &Scene, keys: &[(Id, i32)], by: i32, copy: bool) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    for node in keys.iter().map(|k| &k.0).collect::<BTreeSet<_>>() {
        let frames: BTreeSet<i32> = keys.iter().filter(|k| k.0 == *node).map(|k| k.1).collect();
        b.edit_node(node, |n| {
            for keys in n.keys.values_mut() {
                let moved: Vec<Key> = keys.iter().filter(|k| frames.contains(&k.frame)).map(|k| Key { frame: k.frame.saturating_add(by), ..k.clone() }).collect();
                keys.retain(|k| (copy || !frames.contains(&k.frame)) && !moved.iter().any(|m| m.frame == k.frame));
                keys.extend(moved);
                keys.sort_by_key(|k| k.frame);
            }
        })?;
    }
    Ok(b.done(if copy { "Copy keyframes" } else { "Move keyframes" }))
}

/// Changes the type of the keys at some frames, for one setting or for all.
pub fn set_ease(scene: &Scene, keys: &[(Id, i32)], setting: Option<&str>, ease: Ease) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    for (node, frame) in keys {
        b.edit_node(node, |n| {
            let chosen = n.keys.iter_mut().filter(|(name, _)| setting.is_none_or(|s| s == **name));
            chosen.flat_map(|(_, keys)| keys).filter(|k| k.frame == *frame).for_each(|k| k.ease = ease);
        })?;
    }
    Ok(b.done("Change keyframe type"))
}
