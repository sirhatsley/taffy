//! Sounds on the timeline.

use super::{Builder, Refused, Result, get};
use crate::edit::Transaction;
use crate::record::Sound;
use crate::scene::Scene;
use crate::Id;

/// The layer that a sound is on, and the sound.
pub fn sound<'a>(scene: &'a Scene, id: &Id) -> Option<(&'a Id, &'a Sound)> {
    scene.layers.iter().find_map(|(layer, l)| Some((layer, l.sounds.iter().find(|s| s.id == *id)?)))
}

fn put(b: &mut Builder, layer: &Id, sound: Sound) -> Result<()> {
    if sound.length < 1 || sound.start < 0 || sound.from < 0 {
        return Err(Refused::TooShort);
    }
    if b.scene.group_around(layer).is_some() {
        return Err(Refused::SoundInside);
    }
    if get(&b.scene.layers, layer)?.sounds.iter().any(|s| s.start < sound.end() && sound.start < s.end()) {
        return Err(Refused::Overlap);
    }
    b.edit_layer(layer, |l| l.sounds.push(sound))
}

/// Puts a sound on a layer. There can be drawings or effects on the same frames,
/// but no other sound.
pub fn add_sound(scene: &Scene, layer: &Id, sound: Sound) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    put(&mut b, layer, sound)?;
    Ok(b.done("Add sound"))
}

/// Changes sounds, or moves them to other layers.
pub fn change_sounds(scene: &Scene, changes: &[(Sound, Id)]) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    for (sound, _) in changes {
        let (layer, _) = self::sound(scene, &sound.id).ok_or_else(|| Refused::NotFound(sound.id.clone()))?;
        b.edit_layer(layer, |l| l.sounds.retain(|s| s.id != sound.id))?;
    }
    for (sound, layer) in changes {
        put(&mut b, layer, sound.clone())?;
    }
    Ok(b.done(if changes.len() > 1 { "Change sounds" } else { "Change sound" }))
}

pub fn remove_sounds(scene: &Scene, ids: &[Id]) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    for id in ids {
        let (layer, _) = sound(scene, id).ok_or_else(|| Refused::NotFound(id.clone()))?;
        b.edit_layer(layer, |l| l.sounds.retain(|s| s.id != *id))?;
    }
    Ok(b.done("Delete sound"))
}
