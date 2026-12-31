use crate::record::*;
use crate::scene::Scene;
use crate::Id;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Something wrong with one record.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Problem {
    pub record: String,
    pub message: String,
}

impl Problem {
    pub fn new(record: impl fmt::Display, message: impl Into<String>) -> Problem {
        Problem { record: record.to_string(), message: message.into() }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.record, self.message)
    }
}

/// Checks one cel's art. This is separate because a scene can hold millions of
/// points, and only an edited cel needs checking again.
pub(crate) fn validate_cel(id: &Id, cel: &Cel) -> Option<Problem> {
    cel.art.as_ref()?.all().find_map(|art| validate_art(id, art))
}

fn validate_art(id: &Id, art: &Art) -> Option<Problem> {
    let point_ok = |p: &PathPoint| p.numbers().iter().all(|n| n.is_finite());
    let color_ok = |c: &Color| match c {
        Color::Fixed { rgba, .. } => rgba.iter().all(|n| n.is_finite()),
        Color::Named { .. } | Color::Picked { .. } => true,
    };
    let stroke_ok = |s: &Stroke| {
        color_ok(&s.color) && s.points.iter().all(|p| point_ok(&p.path) && p.width.is_finite() && p.width >= 0.0) && s.pencil.is_none_or(|w| w.is_finite() && w >= 0.0)
    };
    let fill_ok = |f: &Fill| color_ok(&f.color) && f.contours.iter().flatten().all(point_ok);
    let pegs = &art.pegs;
    if pegs.iter().any(|p| p.name.is_empty() || p.at.iter().any(|n| !n.is_finite())) {
        return Some(Problem::new(id, "a peg has no name or an invalid position"));
    }
    if (1..pegs.len()).any(|i| pegs[..i].iter().any(|p| p.name == pegs[i].name)) {
        return Some(Problem::new(id, "two pegs have the same name"));
    }
    let ok = art.strokes.iter().chain(&art.lines).chain(&art.sketches).all(stroke_ok) && art.fills.iter().all(fill_ok);
    (!ok).then(|| Problem::new(id, "a shape contains an invalid number"))
}

/// Checks how a scene's records fit together.
pub(crate) fn validate(s: &Scene) -> BTreeSet<Problem> {
    let mut out = BTreeSet::new();
    let mut bad = |id: &Id, message: String| {
        out.insert(Problem::new(id, message));
    };

    if s.info.length < 1 {
        bad(&s.info.id, "a scene must be at least one frame long".into());
    }
    let rates = &s.info.rates;
    if rates.iter().any(|r| r.0 < 0 || r.1 < 1) || rates.windows(2).any(|w| w[0].0 >= w[1].0) {
        bad(&s.info.id, "frame rates must be in order, and at least one frame long".into());
    }
    if !s.groups.contains_key(&Id::root()) {
        bad(&s.info.id, "the root group is missing".into());
    }

    // IDs are unique across all tables, so a reference is never ambiguous.
    let mut all = BTreeSet::new();
    let tables = [
        s.nodes.keys().collect::<Vec<_>>(),
        s.wires.keys().collect(),
        s.groups.keys().collect(),
        s.layers.keys().collect(),
        s.blocks.keys().collect(),
        s.drawings.keys().collect(),
        s.cels.keys().collect(),
    ];
    for id in tables.into_iter().flatten() {
        if !all.insert(id) {
            bad(id, "this ID is used by two records".into());
        }
    }

    for (id, node) in s.nodes.iter() {
        if let Some(d) = &node.drawing
            && !s.drawings.contains_key(d)
        {
            bad(id, format!("drawing {d} does not exist"));
        }
    }

    for (id, node) in s.nodes.iter() {
        for keys in node.keys.values() {
            if keys.windows(2).any(|w| w[0].frame >= w[1].frame) {
                bad(id, "keyframes must be in order, one per frame".into());
            }
            if !keys.iter().all(crate::Key::is_valid) {
                bad(id, "a keyframe is an invalid number".into());
            }
        }
    }

    let positions = s.nodes.iter().map(|(id, n)| (id, n.position));
    let positions = positions.chain(s.layers.iter().map(|(id, l)| (id, l.position)));
    let positions = positions.chain(s.groups.iter().flat_map(|(id, g)| [(id, g.position), (id, g.output_position)]));
    for (id, p) in positions {
        if p.iter().flatten().any(|n| !n.is_finite()) {
            bad(id, "its position is an invalid number".into());
        }
    }

    // Each row and block sits in exactly one place.
    let mut parents: BTreeMap<&Id, &Id> = BTreeMap::new();
    for (id, group) in s.groups.iter() {
        for row in &group.rows {
            if *row == Id::root() || !(s.groups.contains_key(row) || s.layers.contains_key(row)) {
                bad(id, format!("row {row} does not exist"));
            } else if parents.insert(row, id).is_some() {
                bad(row, "this row is in more than one place".into());
            }
        }
        for node in &group.nodes {
            if s.groups.contains_key(node) && *node != Id::root() {
                if parents.insert(node, id).is_some() {
                    bad(node, "this group is in more than one place".into());
                }
            } else if !s.nodes.contains_key(node) {
                bad(id, format!("node {node} does not exist"));
            }
        }
    }
    for (id, layer) in s.layers.iter() {
        for b in layer.blocks.iter().filter_map(|b| s.blocks.get(b)) {
            if let Some((places, _)) = s.groups.get_key_value(&b.places)
                && parents.insert(places, id).is_some_and(|other| other != id)
            {
                bad(places, "this group is in more than one place".into());
            }
        }
    }
    for id in parents.keys() {
        let (mut at, mut steps) = (*id, 0);
        while let Some(parent) = parents.get(at) {
            (at, steps) = (parent, steps + 1);
            if steps > parents.len() {
                bad(id, "a group contains itself".into());
                break;
            }
        }
    }

    let mut layer_of: BTreeMap<&Id, &Id> = BTreeMap::new();
    let mut placed: BTreeMap<&Id, &Id> = BTreeMap::new();
    for (id, layer) in s.layers.iter() {
        let mut spans = Vec::new();
        if layer.sounds.iter().any(|s| s.length < 1 || s.from < 0 || !s.volume.is_finite() || s.volume < 0.0) {
            bad(id, "a sound must be at least one frame long, and its volume can't be below 0".into());
        }
        for b in &layer.blocks {
            let Some(block) = s.blocks.get(b) else {
                bad(id, format!("block {b} does not exist"));
                continue;
            };
            if layer_of.insert(b, id).is_some() {
                bad(b, "this block is in more than one place".into());
            }
            if placed.insert(&block.places, id).is_some_and(|other| other != id) {
                bad(&block.places, "this is on more than one layer".into());
            }
            spans.push((block.start, block.end(), b));
        }
        spans.sort();
        for pair in spans.windows(2) {
            if pair[1].0 < pair[0].1 {
                bad(id, format!("blocks {} and {} overlap", pair[0].2, pair[1].2));
            }
        }
    }

    for (id, b) in s.blocks.iter() {
        if b.content_length < 1 || b.visible_length < 1 {
            bad(id, "a block must be at least one frame long".into());
        }
        if b.start.checked_add(b.visible_length).is_none() {
            bad(id, "this block ends too late".into());
        }
        if !(s.nodes.contains_key(&b.places) || s.groups.contains_key(&b.places)) {
            bad(id, format!("{} does not exist", b.places));
        }
        if b.cels.windows(2).any(|w| w[0].0 >= w[1].0) {
            bad(id, "cels must be in frame order, one per frame".into());
        }
        if b.cels.iter().any(|(frame, _)| *frame < 0 || *frame >= b.content_length) {
            bad(id, "a cel starts outside the block".into());
        }
        let drawing = s.drawing_of(&b.places).and_then(|d| s.drawings.get(d));
        for (_, cel) in &b.cels {
            if !drawing.is_some_and(|d| d.cels.contains(cel)) {
                bad(id, format!("cel {cel} is not part of this block's drawing"));
            }
        }
    }

    for (id, drawing) in s.drawings.iter() {
        for cel in drawing.cels.iter().filter(|c| !s.cels.contains_key(c)) {
            bad(id, format!("cel {cel} does not exist"));
        }
    }

    check_wires(s, &mut bad);
    out
}

fn check_wires(s: &Scene, bad: &mut impl FnMut(&Id, String)) {
    let exists = |id: &Id| s.nodes.contains_key(id) || s.groups.contains_key(id);
    let mut next: BTreeMap<&Id, Vec<&Id>> = BTreeMap::new();
    let mut incoming: BTreeMap<&Id, usize> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for (id, wire) in s.wires.iter() {
        for end in [&wire.from, &wire.to] {
            if s.layers.contains_key(end) {
                bad(id, "wires can't end at a layer".into());
            } else if !exists(end) {
                bad(id, format!("{end} does not exist"));
            }
        }
        if !seen.insert((&wire.from, &wire.output, &wire.to, &wire.socket)) {
            bad(id, "this connection already exists".into());
        }
        next.entry(&wire.from).or_default().push(&wire.to);
        incoming.entry(&wire.from).or_default();
        *incoming.entry(&wire.to).or_default() += 1;
    }
    // Repeatedly remove things nothing feeds into. Anything left is in, or after, a loop.
    let mut ready: Vec<&Id> = incoming.iter().filter(|(_, n)| **n == 0).map(|(id, _)| *id).collect();
    while let Some(id) = ready.pop() {
        incoming.remove(id);
        for to in next.get(id).into_iter().flatten() {
            let n = incoming.get_mut(to).expect("every wire end is counted");
            *n -= 1;
            if *n == 0 {
                ready.push(to);
            }
        }
    }
    if !incoming.is_empty() {
        bad(&s.info.id, "the graph contains a loop".into());
    }
}
