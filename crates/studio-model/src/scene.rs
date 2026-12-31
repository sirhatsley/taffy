use crate::edit::Transaction;
use crate::json::{Fields, Object, Value};
use crate::record::*;
use crate::{Id, Tag};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub type Table<T> = Arc<BTreeMap<Id, Arc<T>>>;

/// A complete scene. Cloning copies only pointers, so a snapshot can be handed
/// to the renderer or saved while editing continues.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub info: Arc<SceneInfo>,
    pub nodes: Table<Node>,
    pub wires: Table<Wire>,
    pub groups: Table<Group>,
    pub layers: Table<Layer>,
    pub blocks: Table<Block>,
    pub drawings: Table<Drawing>,
    pub cels: Table<Cel>,
    /// The project's node group presets. New drawings are made from them. They
    /// aren't part of the scene, and aren't saved with it.
    pub presets: Arc<crate::Presets>,
    /// The types of nodes that are installed. The same goes for these.
    pub catalog: Arc<crate::Catalog>,
    /// The project's named colors. They aren't part of the scene either, and are
    /// here so that changing them can be undone.
    pub colors: Arc<crate::ColorModels>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneInfo {
    pub id: Id,
    pub name: String,
    /// Length in frames.
    pub length: i32,
    /// Where the animation changes to another rate: the frame, and for how many
    /// frames each picture stays. In order of the frames. Before the first one,
    /// every frame is a new picture.
    pub rates: Vec<(i32, i32)>,
    /// Unknown settings, kept for other versions and plugins.
    pub settings: Object,
    pub extra: Object,
}

/// Something to remember about a frame, such as what still has to be fixed.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub frame: i32,
    pub text: String,
    pub done: bool,
}

/// A marker of the onion skin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    /// The frame that it stays on, or how many pictures it is from the current
    /// one.
    pub at: i32,
    /// From 0 to 1, if it was set for this marker.
    pub opacity: Option<f32>,
}

impl Marker {
    pub fn new(at: i32) -> Marker {
        Marker { at, opacity: None }
    }
}

/// Where notes are saved among the settings of a scene.
const NOTES: &str = "notes";
/// The same for markers of the onion skin that stay on a frame.
const MARKERS: &str = "onionMarkers";

impl SceneInfo {
    /// Anything that isn't a note is left out.
    pub fn notes(&self) -> Vec<Note> {
        let saved = self.settings.iter().find(|(key, _)| key == NOTES).and_then(|(_, v)| v.as_array().ok()).unwrap_or_default();
        let one = |v: &Value| {
            let mut f = Fields::new(v.clone()).ok()?;
            Some(Note { frame: f.read("frame", |v| v.as_int()).ok()?, text: f.string("text").ok()?, done: f.read_or("done", false, |v| v.as_bool()).ok()? })
        };
        saved.iter().filter_map(one).collect()
    }
    /// The frames that the onion skin always shows, in order. Anything that isn't
    /// a marker is left out.
    pub fn onion_markers(&self) -> Vec<Marker> {
        let saved = self.settings.iter().find(|(key, _)| key == MARKERS).and_then(|(_, v)| v.as_array().ok()).unwrap_or_default();
        let one = |v: &Value| {
            let mut f = Fields::new(v.clone()).ok()?;
            let opacity = f.read_or("opacity", None, |v| v.as_float().map(|n| Some(n.clamp(0.0, 1.0)))).ok()?;
            Some(Marker { at: f.read("frame", |v| v.as_int()).ok().filter(|at| *at >= 0)?, opacity })
        };
        let mut all: Vec<Marker> = saved.iter().filter_map(one).collect();
        all.sort_by_key(|m| m.at);
        all.dedup_by_key(|m| m.at);
        all
    }
    pub(crate) fn set_onion_markers(&mut self, markers: &[Marker]) {
        let one = |m: &Marker| {
            let mut out = vec![("frame".to_string(), Value::int(m.at.into()))];
            out.extend(m.opacity.map(|n| ("opacity".into(), Value::float(n))));
            Value::Object(out)
        };
        self.settings.retain(|(key, _)| key != MARKERS);
        if !markers.is_empty() {
            self.settings.push((MARKERS.into(), Value::Array(markers.iter().map(one).collect())));
        }
    }
    pub(crate) fn set_notes(&mut self, notes: &[Note]) {
        let one = |n: &Note| {
            let mut out = vec![("frame".to_string(), Value::int(n.frame.into())), ("text".into(), Value::text(&n.text))];
            if n.done {
                out.push(("done".into(), Value::Bool(true)));
            }
            Value::Object(out)
        };
        self.settings.retain(|(key, _)| key != NOTES);
        if !notes.is_empty() {
            self.settings.push((NOTES.into(), Value::Array(notes.iter().map(one).collect())));
        }
    }
}

/// What a layer shows on one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Active<'a> {
    pub block_id: &'a Id,
    pub block: &'a Block,
    /// The frame within the block's content.
    pub local: i32,
}

/// An effect that is active on a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect<'a> {
    pub id: &'a Id,
    pub node: &'a Node,
    /// The frame that its keyframes count from.
    pub frame: i32,
    /// The length of its content, if that repeats.
    pub looped: Option<i32>,
    /// The cel that a stroke or fill node shows.
    pub cel: Option<&'a Id>,
    /// The layer whose block places it. A node that is only in the graph has none.
    pub layer: Option<&'a Id>,
    /// The frame of the scene.
    pub now: i32,
}

impl Scene {
    pub fn new(name: &str, length: i32) -> Scene {
        let info = SceneInfo { id: Id::new("sc"), name: name.into(), length, rates: vec![], settings: vec![], extra: vec![] };
        let mut scene = Scene::empty(info);
        Arc::make_mut(&mut scene.groups).insert(Id::root(), Arc::new(Group::new(name)));
        scene.with(&crate::commands::upgrade(&scene, 1))
    }

    pub(crate) fn empty(info: SceneInfo) -> Scene {
        Scene {
            info: Arc::new(info),
            nodes: Table::default(),
            wires: Table::default(),
            groups: Table::default(),
            layers: Table::default(),
            blocks: Table::default(),
            drawings: Table::default(),
            cels: Table::default(),
            presets: Arc::default(),
            catalog: Arc::default(),
            colors: Arc::default(),
        }
    }

    /// The scene as it would be after a change, without checking the change.
    pub fn with(&self, transaction: &Transaction) -> Scene {
        let mut scene = self.clone();
        for edit in &transaction.edits {
            scene.apply(edit.clone());
        }
        scene
    }

    /// For how many frames each picture stays at a frame, and since when. The
    /// animation is "on twos" where this is 2.
    pub fn rate_at(&self, frame: i32) -> (i32, i32) {
        let found = self.info.rates.iter().rev().find(|(from, _)| *from <= frame);
        found.map_or((0, 1), |(from, step)| (*from, (*step).max(1)))
    }

    /// The frame that shows on a frame, which is an earlier one while a picture
    /// stays. Everything that draws or edits a frame goes by this one.
    pub fn shown_frame(&self, frame: i32) -> i32 {
        let (from, step) = self.rate_at(frame);
        if step == 1 { frame } else { from + (frame - from) / step * step }
    }

    /// The frame of the picture that comes some pictures later, or earlier.
    pub fn shown_after(&self, frame: i32, pictures: i32) -> i32 {
        let mut at = self.shown_frame(frame);
        for _ in 0..pictures.unsigned_abs() {
            at = if pictures < 0 {
                self.shown_frame(at.saturating_sub(1))
            } else {
                let (from, step) = self.rate_at(at);
                let next = at.saturating_add(if at < from { 1 } else { step });
                // The next rate can start sooner.
                self.info.rates.iter().map(|r| r.0).find(|start| *start > at).map_or(next, |start| next.min(start))
            };
        }
        at
    }

    /// Whether this is the same snapshot. Quick, but scenes that were changed
    /// and changed back may count as different.
    pub fn is_same(&self, other: &Scene) -> bool {
        Arc::ptr_eq(&self.info, &other.info)
            && Arc::ptr_eq(&self.nodes, &other.nodes)
            && Arc::ptr_eq(&self.wires, &other.wires)
            && Arc::ptr_eq(&self.groups, &other.groups)
            && Arc::ptr_eq(&self.layers, &other.layers)
            && Arc::ptr_eq(&self.blocks, &other.blocks)
            && Arc::ptr_eq(&self.drawings, &other.drawings)
            && Arc::ptr_eq(&self.cels, &other.cels)
    }

    /// What a layer shows on a frame. An effect that is always active can be there
    /// without a block on that frame.
    /// `frame` is one of the scene. A layer in a group that a block places goes by the
    /// time of that block, and shows nothing without it.
    pub fn active_block(&self, layer: &Id, frame: i32) -> Option<Active<'_>> {
        self.active_at(layer, self.time_on(layer, frame, 0)?)
    }

    /// The same for a frame that is counted in the group around the layer.
    fn active_at(&self, layer: &Id, frame: i32) -> Option<Active<'_>> {
        let blocks = || self.layers.get(layer).into_iter().flat_map(|l| &l.blocks).filter_map(|id| Some((id, &**self.blocks.get(id)?)));
        let on = blocks().find_map(|(block_id, block)| Some(Active { block_id, block, local: block.local_frame(frame)? }));
        on.or_else(|| self.carried(layer, frame, |places| self.is_always_active(places)))
    }

    /// Where something with blocks is on a frame, whatever else its layer shows
    /// there: in its own block, or around that if it is always active.
    pub fn active_place(&self, places: &Id, frame: i32) -> Option<Active<'_>> {
        let layer = self.layer_of(places)?;
        self.place_at(layer, places, self.time_on(layer, frame, 0)?)
    }

    /// The same for something whose layer is known, and a frame as that counts it.
    pub fn place_at(&self, layer: &Id, places: &Id, frame: i32) -> Option<Active<'_>> {
        let shown = self.active_at(layer, frame).filter(|a| a.block.places == *places);
        shown.or_else(|| self.is_always_active(places).then(|| self.carried(layer, frame, |p| p == places))?)
    }

    /// The group around a layer that a block places, if there is one.
    pub fn group_around(&self, layer: &Id) -> Option<&Id> {
        // Something with a block isn't in another group itself, so there is no need to
        // look at any blocks for the rest. This is asked all the time.
        let mut at = self.group_of(layer)?;
        for _ in 0..=self.groups.len() {
            if *at == Id::root() {
                return None;
            }
            match self.group_of(at) {
                Some(up) => at = up,
                None => return self.layer_of(at).map(|_| at),
            }
        }
        None
    }

    /// A frame of the scene as a layer counts it: from the start of the group that it
    /// is in, if a block places that. `None` if the block isn't there.
    fn time_on(&self, layer: &Id, frame: i32, depth: usize) -> Option<i32> {
        let Some(places) = self.group_around(layer) else { return Some(frame) };
        // Only a damaged scene has a group inside itself.
        let on = self.layer_of(places).filter(|_| depth <= self.groups.len())?;
        let frame = self.time_on(on, frame, depth + 1)?;
        self.active_at(on, frame).filter(|a| a.block.places == *places).map(|a| a.local)
    }

    /// The same, but always with an answer. Without the block, it counts from the
    /// nearest one.
    pub fn frame_on(&self, layer: &Id, frame: i32) -> i32 {
        self.time_on(layer, frame, 0).unwrap_or_else(|| {
            let Some((places, on)) = self.group_around(layer).and_then(|p| Some((p, self.layer_of(p)?))) else { return frame };
            let frame = self.time_on(on, frame, 1).unwrap_or(frame);
            let starts = self.layers[on].blocks.iter().filter_map(|b| self.blocks.get(b)).filter(|b| b.places == *places).map(|b| b.start);
            frame.saturating_sub(starts.min_by_key(|s| s.abs_diff(frame)).unwrap_or(0))
        })
    }

    /// The frame of the scene from which a layer counts, as seen on a frame.
    pub fn origin(&self, layer: &Id, frame: i32) -> i32 {
        frame.saturating_sub(self.frame_on(layer, frame))
    }

    /// Every frame of the scene from which a layer counts, without repeats.
    pub fn origins(&self, layer: &Id) -> Vec<i32> {
        let mut out = vec![0];
        let mut at = layer;
        for _ in 0..=self.groups.len() {
            let Some((places, on)) = self.group_around(at).and_then(|p| Some((p, self.layer_of(p)?))) else { return out };
            let starts: Vec<i32> = self.layers[on].blocks.iter().filter_map(|b| self.blocks.get(b)).filter(|b| b.places == *places).map(|b| b.start).collect();
            out = starts.iter().flat_map(|s| out.iter().map(move |o| o.saturating_add(*s))).collect();
            at = on;
        }
        out
    }

    /// For how many frames a layer has room: as long as the scene, or the longest block
    /// of the group that it is in.
    pub fn length_on(&self, layer: &Id) -> i32 {
        let around = self.group_around(layer).and_then(|p| Some((p, self.layer_of(p)?)));
        let blocks = around.into_iter().flat_map(|(p, on)| self.layers[on].blocks.iter().filter_map(|b| self.blocks.get(b)).filter(move |b| b.places == *p));
        blocks.map(|b| b.content_length).max().unwrap_or(self.info.length)
    }

    /// The block that goes on around itself. Before the first one and between
    /// them, that is the last one that there was, or else the first to come.
    fn carried(&self, layer: &Id, frame: i32, which: impl Fn(&Id) -> bool) -> Option<Active<'_>> {
        let blocks = self.layers.get(layer).into_iter().flat_map(|l| &l.blocks).filter_map(|id| Some((id, &**self.blocks.get(id)?)));
        let blocks = blocks.filter(|(_, b)| which(&b.places) && b.content_length > 0);
        let (block_id, block) = blocks.min_by_key(|(_, b)| if b.start <= frame { (0, i64::from(frame) - i64::from(b.start)) } else { (1, i64::from(b.start)) })?;
        let local = frame.saturating_sub(block.start);
        Some(Active { block_id, block, local: if block.looping { local.rem_euclid(block.content_length) } else { local } })
    }

    /// The layer with blocks that place a node or a group.
    pub fn layer_of(&self, places: &Id) -> Option<&Id> {
        let has = |l: &Layer| l.blocks.iter().filter_map(|b| self.blocks.get(b)).any(|b| b.places == *places);
        self.layers.iter().find(|(_, l)| has(l)).map(|(id, _)| id)
    }

    /// The nodes and groups that the blocks on a layer place, in the order in
    /// which they first show.
    pub fn placed_on(&self, layer: &Id) -> Vec<&Id> {
        let blocks = self.layers.get(layer).into_iter().flat_map(|l| &l.blocks).filter_map(|b| self.blocks.get(b));
        let mut blocks: Vec<&Block> = blocks.map(|b| &**b).collect();
        blocks.sort_by_key(|b| b.start);
        let mut out: Vec<&Id> = vec![];
        for b in blocks {
            if !out.contains(&&b.places) {
                out.push(&b.places);
            }
        }
        out
    }

    /// Whether an effect works on frames where no block shows it.
    pub fn is_always_active(&self, node: &Id) -> bool {
        self.nodes.get(node).is_some_and(|n| n.always_active == Some(true) && !n.draws())
    }

    /// The effect that a layer shows on a frame, or a node that has a block there
    /// or is only in the graph, and where it is in its animation.
    pub fn effect_at<'a>(&'a self, id: &'a Id, frame: i32) -> Option<Effect<'a>> {
        if let Some((id, node)) = self.nodes.get_key_value(id) {
            if let Some(layer) = self.layer_of(id) {
                let active = self.active_place(id, frame)?;
                let cel = node.drawing.as_ref().and_then(|_| self.cel_of(active.block, active.local, frame));
                return Some(Effect { id, node, frame: active.local, looped: active.block.repeats(), cel, layer: Some(layer), now: frame });
            }
            if let Some((layer, active)) = self.follows(id, frame) {
                let cel = self.cel_of(active.block, active.local, frame);
                return Some(Effect { id, node, frame: active.local, looped: active.block.repeats(), cel, layer: Some(layer), now: frame });
            }
            // In a group with a block, it goes by that.
            if let Some((places, layer)) = self.placed_with(id).and_then(|p| Some((p, self.layer_of(p)?))) {
                let active = self.active_place(places, frame)?;
                let cel = node.drawing.as_ref().and_then(|_| self.cel_of(active.block, active.local, frame));
                return Some(Effect { id, node, frame: active.local, looped: active.block.repeats(), cel, layer: Some(layer), now: frame });
            }
            return Some(Effect { id, node, frame, looped: None, cel: self.free_cel(id, frame), layer: None, now: frame });
        }
        let (layer, _) = self.layers.get_key_value(id)?;
        let active = self.active_block(id, frame)?;
        let (id, node) = self.nodes.get_key_value(&active.block.places).filter(|(_, n)| !n.draws())?;
        Some(Effect { id, node, frame: active.local, looped: active.block.repeats(), cel: None, layer: Some(layer), now: frame })
    }

    /// The same for a node inside a drawing that a layer shows on this frame,
    /// including its strokes and fills.
    pub fn effect_inside<'a>(&'a self, layer: &Id, node: &Id, frame: i32) -> Option<Effect<'a>> {
        let (id, _) = self.nodes.get_key_value(node)?;
        self.effect_at(id, frame).filter(|e| e.layer == Some(layer) && self.placed_with(id).is_some())
    }

    /// The drawing behind something a block places: a node, or a group of nodes.
    pub fn drawing_of(&self, places: &Id) -> Option<&Id> {
        if let Some(node) = self.nodes.get(places) {
            return node.drawing.as_ref();
        }
        self.nodes_in(places).into_iter().find_map(|n| self.nodes.get(n)?.drawing.as_ref())
    }

    /// The node that stands for a drawing on the timeline, given what its block
    /// places: the first one that is tagged, where one that was added beside another
    /// of its type comes later. Without a tag it is the first one that
    /// draws, and a Brush before others.
    pub fn main_node<'a>(&'a self, places: &'a Id) -> Option<&'a Id> {
        if self.nodes.contains_key(places) {
            return Some(places);
        }
        let all = self.nodes_in(places);
        let find = |fits: &dyn Fn(&Node) -> bool| all.iter().copied().find(|id| self.nodes.get(id).is_some_and(|n| fits(n)));
        find(&|n| n.tag.is_some() && n.own.is_none()).or_else(|| find(&|n| n.tag.is_some())).or_else(|| find(&|n| self.gives_timing(&n.kind))).or_else(|| find(&|n| n.draws()))
    }

    /// The tag of a node, a group or a layer. A layer has the one of what is on it.
    pub fn tag(&self, id: &Id) -> Option<Tag> {
        let one = |id: &Id| self.nodes.get(id).map(|n| n.tag).or(self.groups.get(id).map(|g| g.tag)).flatten();
        one(id).or_else(|| self.placed_on(id).into_iter().find_map(one))
    }
    pub fn is_tagged(&self, id: &Id) -> bool {
        self.tag(id).is_some()
    }

    /// The group that something is directly in.
    pub fn group_of(&self, id: &Id) -> Option<&Id> {
        self.groups.iter().find(|(_, g)| g.rows.contains(id) || g.nodes.contains(id)).map(|(id, _)| id)
    }

    /// The nodes in a group and in the groups inside of it, in their order.
    pub fn nodes_in<'a>(&'a self, group: &Id) -> Vec<&'a Id> {
        let mut out = vec![];
        let mut stack = vec![group];
        let mut left = self.groups.len() + 1;
        while let Some(group) = stack.pop().and_then(|id| self.groups.get(id)).filter(|_| left > 0) {
            left -= 1;
            let (groups, nodes): (Vec<&Id>, Vec<&Id>) = group.nodes.iter().partition(|n| self.groups.contains_key(n));
            out.extend(nodes);
            stack.extend(group.rows.iter().filter(|r| self.groups.contains_key(r)).chain(groups).rev());
        }
        out
    }

    /// What has the same time as something: what a block places that is or holds it.
    /// Without a block, that is the outermost thing around it that is only in the
    /// graph, which a block could place.
    pub fn whole<'a>(&'a self, id: &'a Id) -> &'a Id {
        if let Some(places) = self.placed_with(id) {
            return places;
        }
        let (mut at, mut found) = (id, id);
        for _ in 0..=self.groups.len() {
            let Some(up) = self.group_of(at) else { break };
            if self.groups[up].nodes.contains(at) {
                found = at;
            }
            at = up;
        }
        found
    }

    /// The cel that a node shows whose drawing has no block. Without one, the first
    /// one shows on every frame, unless a node times the drawing.
    pub fn free_cel(&self, node: &Id, now: i32) -> Option<&Id> {
        let (mut stack, mut seen) = (vec![node], BTreeSet::new());
        while let Some(id) = stack.pop() {
            let Some((id, record)) = self.nodes.get_key_value(id).filter(|(id, n)| n.draws() && seen.insert(*id)) else { continue };
            let Some(drawing) = &record.drawing else {
                stack.extend(self.timing_sources(id));
                continue;
            };
            let whole = self.whole(id);
            if self.layer_of(whole).is_some() {
                continue;
            }
            return match self.timed_by(whole) {
                Some((_, by)) => self.cel_named(whole, by.timing(now)?),
                None => self.drawings.get(drawing)?.cels.first(),
            };
        }
        None
    }

    /// Whether something is in a group, or in a group inside of it.
    pub fn holds(&self, group: &Id, id: &Id) -> bool {
        let mut at = id;
        for _ in 0..=self.groups.len() {
            match self.group_of(at) {
                Some(up) if up == group => return true,
                Some(up) => at = up,
                None => return false,
            }
        }
        false
    }

    /// What a block places that is or holds something.
    pub fn placed_with<'a>(&'a self, id: &'a Id) -> Option<&'a Id> {
        let mut at = id;
        for _ in 0..=self.groups.len() {
            if self.layer_of(at).is_some() {
                return Some(at);
            }
            at = self.group_of(at)?;
        }
        None
    }

    /// The nodes that something without a drawing of its own gets its timing from.
    /// Strokes come with it.
    fn timing_sources(&self, node: &Id) -> impl Iterator<Item = &Id> {
        self.wires.values().filter(move |w| w.to == *node && w.socket == w.output && [TIMING, crate::commands::STROKES].contains(&&*w.socket)).map(|w| &w.from)
    }

    /// What decides which drawing a node shows that has none of its own: the block
    /// that shows the Brush node it gets its timing from, and its layer.
    pub fn follows(&self, node: &Id, frame: i32) -> Option<(&Id, Active<'_>)> {
        let mut at: Vec<&Id> = vec![self.nodes.get_key_value(node).filter(|(_, n)| n.own.is_some() && n.drawing.is_none())?.0];
        for _ in 0..self.nodes.len() {
            let next: Vec<&Id> = at.pop().into_iter().flat_map(|id| self.timing_sources(id)).filter(|n| self.nodes.get(n).is_some_and(|n| n.draws())).collect();
            for from in &next {
                let Some(places) = self.placed_with(from) else { continue };
                let layer = self.layer_of(places)?;
                if let Some(active) = self.active_block(layer, frame).filter(|a| a.block.places == *places) {
                    return Some((layer, active));
                }
            }
            at.extend(next.into_iter().filter(|n| self.nodes[*n].drawing.is_none()));
            if at.is_empty() {
                break;
            }
        }
        None
    }

    /// The drawings that a node can show: its own, or those that it follows.
    pub fn drawings_for(&self, node: &Id) -> Vec<&Id> {
        let (mut out, mut stack, mut seen) = (vec![], vec![node], BTreeSet::new());
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            match self.nodes.get(id).map(|n| &**n) {
                Some(Node { drawing: Some(drawing), .. }) => out.push(drawing),
                Some(n) if n.own.is_some() => stack.extend(self.timing_sources(id)),
                _ => {}
            }
        }
        out
    }

    /// The cel a layer shows on a frame.
    pub fn cel_at(&self, layer: &Id, frame: i32) -> Option<&Id> {
        let active = self.active_block(layer, frame)?;
        self.cel_of(active.block, active.local, frame)
    }

    /// The frames around this one on which a layer goes on showing the same cel.
    pub fn held(&self, layer: &Id, frame: i32) -> Option<std::ops::Range<i32>> {
        let cel = self.cel_at(layer, frame)?;
        let same = |f: i32| self.cel_at(layer, f) == Some(cel);
        let last = self.info.length.max(frame.saturating_add(1));
        let start = (0..frame).rev().take_while(|f| same(*f)).last().unwrap_or(frame);
        let end = (frame.saturating_add(1)..last).take_while(|f| same(*f)).last().unwrap_or(frame) + 1;
        Some(start..end)
    }

    /// The cel that a block shows at a frame within it, which is `now` in the
    /// scene. That follows its own list, unless a node times the drawing.
    pub fn cel_of<'a>(&'a self, block: &'a Block, local: i32, now: i32) -> Option<&'a Id> {
        let Some((_, timing)) = self.timed_by(&block.places) else { return block.cel_at(local).map(|c| c.1) };
        self.cel_named(&block.places, timing.timing(now)?)
    }

    /// The node that decides which cels a drawing shows, given what its block
    /// places. It is connected to one of the nodes with the drawing, and has
    /// something to say. The Brush node only passes the timing on.
    pub fn timed_by(&self, places: &Id) -> Option<(&Id, &Node)> {
        // Few nodes have something to say, so that comes first.
        self.wires.values().filter(|w| w.socket == TIMING).find_map(|w| {
            let (id, node) = self.nodes.get_key_value(&w.from).filter(|(_, n)| !n.timings().is_empty())?;
            let drawn = self.nodes.get(&w.to).is_some_and(|n| n.drawing.is_some());
            (drawn && (w.to == *places || self.holds(places, &w.to))).then_some((id, &**node))
        })
    }

    /// A drawing's cel with some name.
    pub fn cel_named(&self, places: &Id, name: &str) -> Option<&Id> {
        let drawing = self.drawings.get(self.drawing_of(places)?)?;
        drawing.cels.iter().find(|c| self.cels.get(c).is_some_and(|c| c.name == name))
    }
}
