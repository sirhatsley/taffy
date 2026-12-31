//! Changes to the project's named colors, which are in groups. The program calls
//! a [`ColorModel`] a color group.
//!
//! These take the colors and not the scene, since they belong to the project.
//! New things get their ID from the caller, who can refer to them right away.

use super::{Refused, Result};
use crate::edit::{Edit, Transaction};
use crate::json::Value;
use crate::record::*;
use crate::scene::Scene;
use crate::{ColorModel, ColorModels, Id, NamedColor, sorted_models};
use std::collections::BTreeSet;

fn group(all: &ColorModels, id: &Id) -> Result<ColorModel> {
    all.get(id).cloned().ok_or_else(|| Refused::NotFound(id.clone()))
}
fn set(label: &str, groups: impl IntoIterator<Item = (Id, ColorModel)>) -> Transaction {
    Transaction::new(label, groups.into_iter().map(|(id, m)| Edit::Colors(id, Some(Box::new(m)))).collect())
}
/// Changes a group whose colors all have a place.
fn change(all: &ColorModels, id: &Id, label: &str, f: impl FnOnce(&mut ColorModel) -> Result<()>) -> Result<Transaction> {
    let mut new = group(all, id)?;
    new.order = order(&new);
    f(&mut new)?;
    Ok(set(label, [(id.clone(), new)]))
}
fn order(group: &ColorModel) -> Vec<Id> {
    group.sorted().into_iter().map(|c| c.0.clone()).collect()
}
fn free<'a>(taken: impl Iterator<Item = &'a str>, base: &str, first: u32) -> String {
    let taken: Vec<String> = taken.map(str::to_lowercase).collect();
    let name = |n: u32| if n == 0 { base.to_string() } else { format!("{base} {n}") };
    (first..).map(name).find(|n| !taken.contains(&n.to_lowercase())).unwrap_or_default()
}

/// The group that a color is in. Moving a color to another group doesn't change
/// what refers to it, so the group that is saved with it can be an old one.
pub fn group_of<'a>(all: &'a ColorModels, saved: &Id, color: &Id) -> Option<(&'a Id, &'a NamedColor)> {
    let found = |(id, m): (&'a Id, &'a ColorModel)| Some((id, m.colors.get(color)?));
    all.get_key_value(saved).and_then(found).or_else(|| all.iter().find_map(found))
}

/// A name that no other group has, such as "Colors" and then "Colors 2".
pub fn free_group_name(all: &ColorModels) -> String {
    let names = || all.values().map(|m| &*m.name);
    if all.is_empty() { free(names(), "Colors", 0) } else { free(names(), "Group", 1) }
}

/// Adds an empty group at the end.
pub fn add_color_group(all: &ColorModels, id: &Id, name: &str) -> Transaction {
    let place = all.values().map(|m| m.place + 1).max().unwrap_or(0);
    set("Add color group", [(id.clone(), ColorModel { place, ..ColorModel::new(name) })])
}

pub fn rename_color_group(all: &ColorModels, id: &Id, name: &str) -> Result<Transaction> {
    let new = ColorModel { name: name.into(), ..group(all, id)? };
    Ok(set("Rename color group", [(id.clone(), new)]))
}

/// Copies a group and its colors, to change them for another light or costume.
/// The copy comes after it.
pub fn copy_color_group(all: &ColorModels, id: &Id, new: &Id) -> Result<Transaction> {
    let old = group(all, id)?;
    let mut copy = ColorModel { name: free(all.values().map(|m| &*m.name), &format!("{} copy", old.name), 0), colors: Default::default(), order: vec![], ..old.clone() };
    for (_, color) in old.sorted() {
        copy.add(Id::new("k"), color.clone());
    }
    let mut ids: Vec<Id> = sorted_models(all).into_iter().map(|m| m.0.clone()).collect();
    let at = ids.iter().position(|i| i == id).map_or(ids.len(), |i| i + 1);
    ids.insert(at, new.clone());
    let mut with = all.clone();
    with.insert(new.clone(), copy);
    let mut out = set("Duplicate color group", placed(&with, &ids));
    // It has to be there, even if its place didn't change.
    if !out.edits.iter().any(|e| matches!(e, Edit::Colors(id, _) if id == new)) {
        out.edits.push(Edit::Colors(new.clone(), with.get(new).cloned().map(Box::new)));
    }
    Ok(out)
}

/// The groups whose place changes when they are listed like this.
fn placed(all: &ColorModels, ids: &[Id]) -> Vec<(Id, ColorModel)> {
    let new = ids.iter().enumerate().filter_map(|(i, id)| Some((id, all.get(id)?, i as i32)));
    new.filter(|(_, m, place)| m.place != *place).map(|(id, m, place)| (id.clone(), ColorModel { place, ..m.clone() })).collect()
}

/// Puts a group in front of the one that is at `to` now, or last.
pub fn move_color_group(all: &ColorModels, id: &Id, to: usize) -> Result<Transaction> {
    let mut ids: Vec<Id> = sorted_models(all).into_iter().map(|m| m.0.clone()).collect();
    let from = ids.iter().position(|i| i == id).ok_or_else(|| Refused::NotFound(id.clone()))?;
    ids.remove(from);
    ids.insert((if to > from { to - 1 } else { to }).min(ids.len()), id.clone());
    Ok(set("Move color group", placed(all, &ids)))
}

pub fn remove_color_group(all: &ColorModels, id: &Id) -> Result<Transaction> {
    group(all, id)?;
    Ok(Transaction::new("Delete color group", vec![Edit::Colors(id.clone(), None)]))
}

/// Adds a color at the end of a group. Without a name, it gets a number. The very
/// first color comes with its group.
pub fn add_color(all: &ColorModels, to: &Id, id: &Id, name: Option<&str>, rgba: [f32; 4]) -> Result<Transaction> {
    if all.is_empty() {
        let first = ColorModels::from([(to.clone(), ColorModel::new(&free_group_name(all)))]);
        return add_color(&first, to, id, name, rgba);
    }
    change(all, to, "Add color", |m| {
        let name = name.map_or_else(|| free(m.colors.values().map(|c| &*c.name), "Color", 1), String::from);
        m.add(id.clone(), NamedColor::new(&name, rgba));
        Ok(())
    })
}

fn change_color(all: &ColorModels, id: &Id, label: &str, f: impl FnOnce(&mut NamedColor)) -> Result<Transaction> {
    let missing = || Refused::NotFound(id.clone());
    let (from, _) = group_of(all, id, id).ok_or_else(missing)?;
    change(all, from, label, |m| {
        f(m.colors.get_mut(id).ok_or_else(missing)?);
        Ok(())
    })
}

pub fn rename_color(all: &ColorModels, id: &Id, name: &str) -> Result<Transaction> {
    change_color(all, id, "Rename color", |c| c.name = name.into())
}

/// Changes everything that uses a color.
pub fn set_color(all: &ColorModels, id: &Id, rgba: [f32; 4]) -> Result<Transaction> {
    if rgba.iter().any(|n| !n.is_finite()) {
        return Err(Refused::NotHere);
    }
    change_color(all, id, "Change color", |c| (c.space, c.rgba) = ("linear-srgb".into(), rgba))
}

/// Copies a color. The copy comes after it.
pub fn copy_color(all: &ColorModels, id: &Id, new: &Id) -> Result<Transaction> {
    let (from, color) = group_of(all, id, id).ok_or_else(|| Refused::NotFound(id.clone()))?;
    change(all, from, "Duplicate color", |m| {
        let name = free(m.colors.values().map(|c| &*c.name), &format!("{} copy", color.name), 0);
        m.colors.insert(new.clone(), NamedColor { name, ..color.clone() });
        let at = m.order.iter().position(|i| i == id).map_or(m.order.len(), |i| i + 1);
        m.order.insert(at, new.clone());
        Ok(())
    })
}

/// Puts a color in front of the one that is at `at` in a group now, or last.
/// What uses it keeps it, also when the group is another one.
pub fn move_color(all: &ColorModels, id: &Id, to: &Id, at: usize) -> Result<Transaction> {
    let missing = || Refused::NotFound(id.clone());
    let (from, color) = group_of(all, id, id).ok_or_else(missing)?;
    if from == to {
        return change(all, to, "Move color", |m| {
            let now = m.order.iter().position(|i| i == id).ok_or_else(missing)?;
            m.order.remove(now);
            m.order.insert((if at > now { at - 1 } else { at }).min(m.order.len()), id.clone());
            Ok(())
        });
    }
    if group(all, to)?.colors.contains_key(id) {
        return Err(Refused::SameColor);
    }
    let mut out = change(all, from, "Move color", |m| {
        m.colors.remove(id);
        m.order.retain(|i| i != id);
        Ok(())
    })?;
    let added = change(all, to, "Move color", |m| {
        m.colors.insert(id.clone(), color.clone());
        m.order.insert(at.min(m.order.len()), id.clone());
        Ok(())
    })?;
    out.edits.extend(added.edits);
    Ok(out)
}

pub fn remove_color(all: &ColorModels, id: &Id) -> Result<Transaction> {
    let (from, _) = group_of(all, id, id).ok_or_else(|| Refused::NotFound(id.clone()))?;
    change(all, from, "Delete color", |m| {
        m.colors.remove(id);
        m.order.retain(|i| i != id);
        Ok(())
    })
}

/// How many shapes and settings of nodes in a scene use some named colors.
pub fn color_uses(scene: &Scene, colors: &BTreeSet<Id>) -> usize {
    let used = |color: &Color| match color {
        Color::Named { color, .. } => colors.contains(color),
        Color::Picked { params, .. } => params.iter().any(|(key, v)| key == "color" && v.as_id().is_ok_and(|id| colors.contains(&id))),
        Color::Fixed { .. } => false,
    };
    let art = scene.cels.values().filter_map(|c| c.art.as_ref()).flat_map(|a| a.all());
    let shapes = art.flat_map(|a| a.strokes.iter().chain(&a.lines).chain(&a.sketches).map(|s| &s.color).chain(a.fills.iter().map(|f| &f.color)));
    let setting = |v: &Value| matches!(v, Value::Object(_)) && Color::read(v.clone()).is_ok_and(|c| used(&c));
    let settings = scene.nodes.values().flat_map(|n| &n.params).filter(|(_, v)| setting(v));
    shapes.filter(|c| used(c)).count() + settings.count()
}
