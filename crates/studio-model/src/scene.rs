use crate::edit::Transaction;
use crate::json::{Fields, Object, Value};
use crate::record::*;
use crate::Id;
use std::collections::BTreeMap;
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

/// Where notes are saved among the settings of a scene.
const NOTES: &str = "notes";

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
    pub fn active_block(&self, layer: &Id, frame: i32) -> Option<Active<'_>> {
        let blocks = || self.layers.get(layer).into_iter().flat_map(|l| &l.blocks).filter_map(|id| Some((id, &**self.blocks.get(id)?)));
        let on = blocks().find_map(|(block_id, block)| Some(Active { block_id, block, local: block.local_frame(frame)? }));
        on.or_else(|| {
            // Before the first block and between blocks, it goes on from the last
            // one that it had, or waits for the first.
            let always = blocks().filter(|(_, b)| self.is_always_active(&b.places) && b.content_length > 0);
            let (block_id, block) = always.min_by_key(|(_, b)| if b.start <= frame { (0, i64::from(frame) - i64::from(b.start)) } else { (1, i64::from(b.start)) })?;
            let local = frame.saturating_sub(block.start);
            Some(Active { block_id, block, local: if block.looping { local.rem_euclid(block.content_length) } else { local } })
        })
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
        self.nodes.get(node).is_some_and(|n| n.always_active == Some(true) && n.drawing.is_none())
    }

    /// The effect that a layer shows on a frame, or a node that has a block there
    /// or is only in the graph, and where it is in its animation.
    pub fn effect_at<'a>(&'a self, id: &'a Id, frame: i32) -> Option<Effect<'a>> {
        if let Some((id, node)) = self.nodes.get_key_value(id) {
            if let Some(layer) = self.layer_of(id) {
                return self.effect_at(layer, frame).filter(|e| e.id == id);
            }
            return Some(Effect { id, node, frame, looped: None, cel: None, layer: None, now: frame });
        }
        let (layer, _) = self.layers.get_key_value(id)?;
        let active = self.active_block(id, frame)?;
        let (id, node) = self.nodes.get_key_value(&active.block.places).filter(|(_, n)| n.drawing.is_none())?;
        Some(Effect { id, node, frame: active.local, looped: active.block.repeats(), cel: None, layer: Some(layer), now: frame })
    }

    /// The same for a node inside a drawing that a layer shows on this frame,
    /// including its strokes and fills.
    pub fn effect_inside<'a>(&'a self, layer: &Id, node: &Id, frame: i32) -> Option<Effect<'a>> {
        let (layer, _) = self.layers.get_key_value(layer)?;
        let active = self.active_block(layer, frame)?;
        let (id, node) = self.nodes.get_key_value(node)?;
        let cel = node.drawing.as_ref().and_then(|_| self.cel_of(active.block, active.local, frame));
        let here = self.groups.get(&active.block.places)?.nodes.contains(id);
        here.then_some(Effect { id, node, frame: active.local, looped: active.block.repeats(), cel, layer: Some(layer), now: frame })
    }

    /// The drawing behind something a block places: a node, or a group of nodes.
    pub fn drawing_of(&self, places: &Id) -> Option<&Id> {
        if let Some(node) = self.nodes.get(places) {
            return node.drawing.as_ref();
        }
        self.groups.get(places)?.nodes.iter().find_map(|n| self.nodes.get(n)?.drawing.as_ref())
    }

    /// The cel a layer shows on a frame.
    pub fn cel_at(&self, layer: &Id, frame: i32) -> Option<&Id> {
        let active = self.active_block(layer, frame)?;
        self.cel_of(active.block, active.local, frame)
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
        let mut wires = self.wires.values().filter(|w| w.socket == TIMING).filter(|w| {
            let drawn = self.nodes.get(&w.to).is_some_and(|n| n.drawing.is_some());
            drawn && (w.to == *places || self.groups.get(places).is_some_and(|g| g.nodes.contains(&w.to)))
        });
        wires.find_map(|w| self.nodes.get_key_value(&w.from).map(|(id, n)| (id, &**n)).filter(|(_, n)| !n.timings().is_empty()))
    }

    /// A drawing's cel with some name.
    pub fn cel_named(&self, places: &Id, name: &str) -> Option<&Id> {
        let drawing = self.drawings.get(self.drawing_of(places)?)?;
        drawing.cels.iter().find(|c| self.cels.get(c).is_some_and(|c| c.name == name))
    }
}
