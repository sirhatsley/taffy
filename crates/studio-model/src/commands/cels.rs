//! Single drawings: which one shows where, copies of them, and their names.

use super::{Builder, Refused, Result, get, next_name};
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
