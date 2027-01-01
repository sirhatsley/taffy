//! Single drawings: which one shows where, copies of them, and their names.

use super::{Builder, Place, Refused, Result, add_part, get, move_row, next_name, parent};
use crate::edit::{Edit, Transaction};
use crate::record::*;
use crate::scene::{Note, Scene, SceneInfo};
use crate::Id;
use std::sync::Arc;

impl Builder {
    /// Shows a cel from a frame of a block on, until the next one starts.
    fn expose(&mut self, block_id: &Id, local: i32, cel: &Id) -> Result<()> {
        let mut block = get(&self.scene.blocks, block_id)?;
        match block.cels.binary_search_by_key(&local, |(frame, _)| *frame) {
            Ok(i) => block.cels[i].1 = cel.clone(),
            Err(i) => block.cels.insert(i, (local, cel.clone())),
        }
        self.push(Edit::Block(block_id.clone(), Some(Arc::new(block))));
        Ok(())
    }
}

/// Shows another drawing of the same block from this frame on, instead of the one
/// that is there. The same drawing can show any number of times.
pub fn expose_cel(scene: &Scene, layer: &Id, frame: i32, cel: &Id) -> Result<Transaction> {
    let active = scene.active_block(layer, frame).ok_or(Refused::NoBlock)?;
    if scene.timed_by(&active.block.places).is_some() {
        return Err(Refused::Timed);
    }
    let drawing = scene.drawing_of(&active.block.places).and_then(|d| scene.drawings.get(d)).ok_or(Refused::NotADrawing)?;
    if !drawing.cels.contains(cel) {
        return Err(Refused::NotHere);
    }
    let mut b = Builder::new(scene);
    if active.block.cel_at(active.local).is_none_or(|(_, now)| now != cel) {
        b.expose(active.block_id, active.local, cel)?;
    }
    Ok(b.done("Change drawing"))
}

/// Starts a new drawing on this frame that is a copy of the one that shows.
/// Returns the new one.
pub fn duplicate_cel(scene: &Scene, layer: &Id, frame: i32) -> Result<(Transaction, Id)> {
    let active = scene.active_block(layer, frame).ok_or(Refused::NoBlock)?;
    if scene.timed_by(&active.block.places).is_some() {
        return Err(Refused::Timed);
    }
    let (_, old) = active.block.cel_at(active.local).ok_or(Refused::NotADrawing)?;
    let art = get(&scene.cels, old)?.art.ok_or(Refused::MissingArt)?;
    let drawing_id = scene.drawing_of(&active.block.places).ok_or(Refused::NotADrawing)?;
    let mut drawing = get(&scene.drawings, drawing_id)?;
    let base = scene.groups.get(&active.block.places).map_or("cel", |g| &g.name);
    let name = next_name(base, drawing.cels.iter().filter_map(|c| scene.cels.get(c)).map(|c| c.name.as_str()));
    let mut b = Builder::new(scene);
    let id = Id::new("c");
    b.push(Edit::Cel(id.clone(), Some(Arc::new(Cel { art: Some(art), ..Cel::new(&name) }))));
    drawing.cels.push(id.clone());
    b.push(Edit::Drawing(drawing_id.clone(), Some(Arc::new(drawing))));
    b.expose(active.block_id, active.local, &id)?;
    Ok((b.done("Duplicate drawing"), id))
}

/// Puts art on a new drawing on a layer of its own, just in front of `layer`. It
/// shows for as long as the cel on this frame does. `node` is what showed the art
/// until now, and the new drawing shows it with a node of the same type. Returns the
/// layer and that node.
pub fn draw_on_new_layer(scene: &Scene, layer: &Id, frame: i32, node: &Id, name: &str, art: Art) -> Result<(Transaction, [Id; 2])> {
    let (beside, node) = (get(&scene.layers, layer)?, get(&scene.nodes, node)?);
    let home = parent(scene, layer).ok_or(Refused::NotHere)?;
    let held = scene.held(layer, frame).ok_or(Refused::NoBlock)?;
    let mut b = Builder::new(scene);
    let id = Id::new("l");
    // New drawings on it are made in the same way.
    let single = beside.node.filter(|kind| *kind == node.kind);
    let record = Layer { z: beside.z, preset: beside.preset, node: single, onion_skin: beside.onion_skin, ..Layer::new(name) };
    b.push(Edit::Layer(id.clone(), Some(Arc::new(record))));
    b.add_row(&home, &id)?;
    let block_id = b.add_drawing(&id, held.start)?;
    let mut block = get(&b.scene.blocks, &block_id)?;
    (block.content_length, block.visible_length) = (held.end - held.start, held.end - held.start);
    let (places, cel) = (block.places.clone(), block.cels[0].1.clone());
    b.push(Edit::Block(block_id, Some(Arc::new(block))));
    let find = |s: &Scene| {
        let all = if s.nodes.contains_key(&places) { vec![&places] } else { s.nodes_in(&places) };
        // A sketch stays one, and lines don't become one.
        let fits = all.into_iter().filter(|n| s.nodes.get(n).is_some_and(|n| n.kind == node.kind && n.drawing.is_some() && n.is_sketch() == node.is_sketch()));
        fits.min_by_key(|n| (s.nodes[*n].params != node.params, s.nodes[*n].own.is_some())).cloned()
    };
    let to = match find(&b.scene) {
        Some(to) => to,
        None => {
            let new = Node { own: None, drawing: None, position: None, tag: None, ..node.clone() };
            let (added, new) = add_part(&b.scene, &places, new)?;
            added.edits.into_iter().for_each(|e| b.push(e));
            new
        }
    };
    b.edit_node(&to, |n| n.params = node.params.clone())?;
    let own = b.scene.nodes[&to].own.clone();
    b.change_art(&cel, |a| a.set_own(own.as_deref(), art))?;
    let placed = move_row(&b.scene, &id, &Place::Above(layer.clone()))?;
    placed.edits.into_iter().for_each(|e| b.push(e));
    Ok((b.done("Add drawing"), [id, to]))
}

/// Gives a drawing another name, which no other one in the same drawing group has.
pub fn rename_cel(scene: &Scene, cel: &Id, name: &str) -> Result<Transaction> {
    let name = name.trim();
    let beside = scene.drawings.values().filter(|d| d.cels.contains(cel)).flat_map(|d| &d.cels).filter(|c| *c != cel);
    if name.is_empty() || beside.filter_map(|c| scene.cels.get(c)).any(|c| c.name == name) {
        return Err(Refused::BadName);
    }
    let mut b = Builder::new(scene);
    let record = Cel { name: name.into(), ..get(&scene.cels, cel)? };
    b.push(Edit::Cel(cel.clone(), Some(Arc::new(record))));
    Ok(b.done("Rename drawing"))
}

/// Replaces the notes of a scene. They are kept in the order of their frames.
pub fn set_notes(scene: &Scene, mut notes: Vec<Note>) -> Transaction {
    notes.sort_by_key(|n| n.frame);
    let mut info = SceneInfo::clone(&scene.info);
    info.set_notes(&notes);
    Transaction::new("Change notes", vec![Edit::Info(Arc::new(info))])
}
