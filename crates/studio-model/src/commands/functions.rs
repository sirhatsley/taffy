//! Changes made in the function editor: single keys of single settings.

use super::timeline::{change_ease, put};
use super::{Builder, Refused, Result};
use crate::edit::Transaction;
use crate::keys::{Ease, Key, Side, make_curve};
use crate::scene::Scene;
use crate::{Expression, Id};
use std::collections::{BTreeMap, BTreeSet};

/// One key: the node, the setting, and the frame that the key is saved with.
pub type Point = (Id, String, i32);

impl Builder {
    /// Changes the keys of every setting that has some of the points. `change`
    /// also gets their frames.
    fn edit_points(&mut self, points: &[Point], mut change: impl FnMut(&mut Vec<Key>, &BTreeSet<i32>)) -> Result<()> {
        let mut all: BTreeMap<&Id, BTreeMap<&str, BTreeSet<i32>>> = BTreeMap::new();
        for (node, setting, frame) in points {
            all.entry(node).or_default().entry(setting).or_default().insert(*frame);
        }
        for (node, settings) in all {
            self.edit_node(node, |n| {
                for (setting, frames) in &settings {
                    if let Some(keys) = n.keys.get_mut(*setting) {
                        change(keys, frames);
                    }
                }
            })?;
        }
        Ok(())
    }
}

/// Moves keys to other frames, and changes their numbers by the same amount.
/// They replace any that are there.
pub fn move_points(scene: &Scene, points: &[Point], by: i32, more: f32) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    b.edit_points(points, |keys, frames| {
        let moved: Vec<Key> = keys.iter().filter(|k| frames.contains(&k.frame)).map(|k| Key { frame: k.frame.saturating_add(by), value: if k.list.is_empty() { k.value + more } else { k.value }, ..k.clone() }).collect();
        keys.retain(|k| !frames.contains(&k.frame) && !moved.iter().any(|m| m.frame == k.frame));
        keys.extend(moved);
        keys.sort_by_key(|k| k.frame);
    })?;
    Ok(b.done("Move keyframes"))
}

/// Deletes keys. A setting without any left keeps the last number it had.
pub fn remove_points(scene: &Scene, points: &[Point]) -> Result<Transaction> {
    let none = Ok(Transaction::new("Delete keyframe", vec![]));
    points.iter().fold(none, |t: Result<Transaction>, (node, setting, frame)| t?.then(scene, |s| super::remove_keys(s, &[(node.clone(), *frame)], Some(setting))))
}

/// Gives one key another number.
pub fn set_point(scene: &Scene, point: &Point, value: f32) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    b.edit_points(std::slice::from_ref(point), |keys, frames| keys.iter_mut().filter(|k| frames.contains(&k.frame)).for_each(|k| k.value = value))?;
    Ok(b.done("Change keyframe"))
}

pub fn set_point_ease(scene: &Scene, points: &[Point], ease: Ease) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    b.edit_points(points, |keys, frames| {
        for i in 0..keys.len() {
            if frames.contains(&keys[i].frame) {
                change_ease(keys, i, ease);
            }
        }
    })?;
    Ok(b.done("Change keyframe type"))
}

/// Lets the two handles of keys have directions of their own, or lines them up.
/// Keys that aren't curves become some.
pub fn set_corner(scene: &Scene, points: &[Point], corner: bool) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    b.edit_points(points, |keys, frames| {
        for i in (0..keys.len()).filter(|i| frames.contains(&keys[*i].frame)).collect::<Vec<_>>() {
            make_curve(keys, i);
            let key = &mut keys[i];
            if key.ease != Ease::Curve {
                continue;
            }
            if key.corner && !corner {
                // Halfway between the two directions.
                let steep = key.handles.map(|[x, y]| if x.abs() < FLAT { 0.0 } else { y / x });
                let middle = (steep[0] + steep[1]) / 2.0;
                key.handles.iter_mut().for_each(|h| h[1] = h[0] * middle);
            }
            key.corner = corner;
        }
    })?;
    Ok(b.done("Change handles"))
}

/// Handles that go less far than this have no useful direction, in frames.
const FLAT: f32 = 0.05;

/// Drags a handle of a key to a place, which counts from the key. The other one
/// turns along, unless the key is a corner. The parts of the curve that this is
/// for become [`Ease::Curve`], and otherwise keep their shape.
pub fn set_handle(scene: &Scene, point: &Point, side: Side, to: [f32; 2], corner: bool) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    b.edit_points(std::slice::from_ref(point), |keys, frames| {
        let Some(i) = keys.iter().position(|k| frames.contains(&k.frame)) else { return };
        if side == Side::Left && i > 0 {
            make_curve(keys, i - 1);
        }
        make_curve(keys, i);
        let key = &mut keys[i];
        if key.ease != Ease::Curve {
            return;
        }
        key.corner |= corner;
        let (own, other) = if side == Side::Left { (0, 1) } else { (1, 0) };
        let x = if side == Side::Left { to[0].min(0.0) } else { to[0].max(0.0) };
        key.handles[own] = [x, to[1]];
        if !key.corner && x.abs() >= FLAT {
            key.handles[other][1] = key.handles[other][0] * to[1] / x;
        }
    })?;
    Ok(b.done("Change curve"))
}

/// Gives a key a formula, which counts until the next key. Without a key on that
/// frame, one is added with the number `value`.
pub fn set_expression(scene: &Scene, point: &Point, value: f32, text: &str) -> Result<Transaction> {
    let (node, setting, frame) = point;
    if super::get(&scene.nodes, node)?.keys.get(setting).is_some_and(|keys| keys.iter().any(|k| !k.list.is_empty())) {
        return Err(Refused::NotHere);
    }
    let mut b = Builder::new(scene);
    b.edit_node(node, |n| {
        let keys = n.keys.entry(setting.clone()).or_default();
        if !keys.iter().any(|k| k.frame == *frame) {
            put(keys, Key::number(*frame, value, Ease::default()));
        }
        for key in keys.iter_mut().filter(|k| k.frame == *frame) {
            key.set_ease(Ease::Expression);
            key.expression = Some(Expression::new(text));
        }
    })?;
    Ok(b.done("Change expression"))
}
