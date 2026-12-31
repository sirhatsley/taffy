//! Pictures, series of pictures, and videos.

use super::{Builder, Refused, Result, get, resize_block};
use crate::edit::{Edit, Transaction};
use crate::record::*;
use crate::scene::Scene;
use crate::Id;
use std::sync::Arc;

/// The type of the node that shows the picture of a drawing.
pub const BITMAP: &str = "core.bitmap";
/// What a node saves its files under, if it plays them from the start of its
/// block. Trimming such a block leaves the files where they are on the timeline.
pub const FILES: &str = "media";

/// Whether something plays files.
pub fn plays_files(scene: &Scene, places: &Id) -> bool {
    scene.nodes.get(places).is_some_and(|n| n.drawing.is_none() && n.params.iter().any(|(key, _)| key == FILES))
}

/// Puts pictures on a layer with drawings, one on each frame. A frame that holds
/// an earlier drawing gets a new one, and a drawing that starts there keeps its
/// strokes. The block gets longer if it has to.
pub fn place_pictures(scene: &Scene, layer: &Id, frame: i32, files: &[String]) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    for (i, file) in files.iter().enumerate() {
        let at = frame.saturating_add(i as i32);
        // The first one may start a block of its own.
        if i > 0 && b.scene.active_block(layer, at).is_none() {
            let blocks = get(&b.scene.layers, layer)?.blocks;
            let at = b.scene.frame_on(layer, at);
            let before = blocks.iter().find_map(|id| Some((id.clone(), b.scene.blocks.get(id)?.clone())).filter(|(_, block)| block.end() == at && !block.looping));
            if let Some((id, block)) = before {
                let longer = resize_block(&b.scene, &id, block.visible_length + 1)?;
                longer.edits.into_iter().for_each(|e| b.push(e));
            }
        }
        let cel = b.cel_for_stroke(layer, at, true)?;
        b.change_art(&cel, |art| art.picture = Some(file.clone()))?;
    }
    Ok(b.done(if files.len() > 1 { "Load pictures" } else { "Load picture" }))
}

/// Changes how many frames of its files a block skips.
pub fn set_from(scene: &Scene, block: &Id, from: i32) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let record = Block { from, ..get(&scene.blocks, block)? };
    b.push(Edit::Block(block.clone(), Some(Arc::new(record))));
    Ok(b.done("Change offset"))
}

/// Makes a block as long as what it plays, or as long as there is room for.
pub fn fit_block(scene: &Scene, block: &Id, length: i32) -> Result<Transaction> {
    let record = scene.blocks.get(block).ok_or_else(|| Refused::NotFound(block.clone()))?;
    let layer = scene.layers.values().find(|l| l.blocks.contains(block));
    let others = layer.into_iter().flat_map(|l| &l.blocks).filter_map(|b| scene.blocks.get(b));
    let next = others.map(|b| b.start).filter(|start| *start > record.start).min().unwrap_or(i32::MAX);
    resize_block(scene, block, length.min(next.saturating_sub(record.start)))
}

/// The pictures of all drawings in a scene, each once.
pub fn pictures_in(scene: &Scene) -> Vec<&str> {
    let mut all: Vec<&str> = scene.cels.values().filter_map(|c| c.art.as_ref()).flat_map(|a| a.all().filter_map(|a| a.picture.as_deref())).collect();
    all.sort_unstable();
    all.dedup();
    all
}
