//! Walks a scene at one frame and lists what to draw, front to back.

use crate::compile::Shapes;
use studio_api::color::Swatches;
use studio_api::{Media, Picture};
use studio_api::node::{Data, Eval, GpuValue, Input, MapResult, PegValue, Role, Shown, ValueType};
use studio_api::host::{CelShapes, Host};
use crate::registry::{NodeKind, Registry, checked_output};
use std::ops::RangeInclusive;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use studio_model::json::{Object, Value};
use studio_model::order::{inputs, layers, timeline_order};
use studio_model::{Block, Effect, IMAGE, Id, MATTE, Node, Problem, Scene, TIMING, Wire, commands as cmd};

/// How one layer is drawn. Two layers with the same structure share a program.
#[derive(Clone, Debug)]
pub(crate) enum Expr {
    /// A node type, its values, and its input unless it is a source. `live` has
    /// the values for a stroke that is being drawn, if the node shows it. `matte`
    /// is the second picture of a node that takes one.
    Node { kind: usize, values: Vec<GpuValue>, live: Option<Vec<GpuValue>>, input: Option<Box<Expr>>, matte: Option<Box<Expr>> },
    /// Several layers blended into one, front to back.
    Flat(Vec<Expr>),
}

impl Expr {
    /// Whether they draw the same thing, apart from a stroke that is being drawn.
    pub fn is_same(&self, other: &Expr) -> bool {
        let value = |(a, b): (&GpuValue, &GpuValue)| match (a, b) {
            (GpuValue::Float(a), GpuValue::Float(b)) => a == b,
            (GpuValue::Vec2(a), GpuValue::Vec2(b)) => a == b,
            (GpuValue::Vec4(a), GpuValue::Vec4(b)) => a == b,
            // Each cel is converted once.
            (GpuValue::Shapes(a), GpuValue::Shapes(b)) => Arc::ptr_eq(a, b),
            (GpuValue::Numbers(a), GpuValue::Numbers(b)) => a == b,
            (GpuValue::Picture(a), GpuValue::Picture(b)) => a.image.as_ref().map(Arc::as_ptr) == b.image.as_ref().map(Arc::as_ptr),
            _ => false,
        };
        match (self, other) {
            (Expr::Flat(a), Expr::Flat(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.is_same(b)),
            (Expr::Node { kind, values, input, matte, .. }, Expr::Node { kind: other, values: others, input: from, matte: with, .. }) => {
                let same = |a: &Option<Box<Expr>>, b: &Option<Box<Expr>>| match (a, b) {
                    (Some(a), Some(b)) => a.is_same(b),
                    (None, None) => true,
                    _ => false,
                };
                kind == other && same(input, from) && same(matte, with) && values.iter().zip(others).all(value)
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub z: i32,
    /// The layer it is from.
    pub layer: Option<Id>,
    pub expr: Expr,
}

/// A stroke that is still being drawn, shown in front of the cel's own strokes.
#[derive(Clone)]
pub(crate) struct Live {
    pub cel: Id,
    /// Which node of the drawing it is for. See [`Node::own`].
    pub own: Option<String>,
    pub shapes: CelShapes,
}

/// One node between a drawing and the output.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub kind: usize,
    pub values: Vec<GpuValue>,
}

/// The block being shown, and the frame within its content.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    block: Option<&'a Block>,
    /// The layer that the block is on.
    layer: Option<&'a Id>,
    local: i32,
    /// The frame of the scene.
    frame: i32,
}

impl<'a> Place<'a> {
    fn plain(frame: i32) -> Place<'a> {
        Place { block: None, layer: None, local: frame, frame }
    }
    /// Where an effect is on its frame.
    pub fn of(scene: &'a Scene, effect: &Effect<'a>) -> Place<'a> {
        let own = || scene.active_place(effect.id, effect.now);
        let block = effect.layer.and_then(|l| own().or_else(|| scene.active_block(l, effect.now))).map(|a| a.block);
        Place { block, layer: effect.layer, local: effect.frame, frame: effect.now }
    }
}

/// How a node is used by the interface. Compiling leaves it at the default.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    pub unit: f32,
    pub scale: f32,
    pub pixel: f32,
    pub pointer: Option<[f32; 2]>,
    pub tool_values: &'a Object,
    pub tool: Option<&'a str>,
}

pub(crate) static NOTHING: Object = vec![];

impl Default for View<'_> {
    fn default() -> Self {
        View { unit: 1.0, scale: 1.0, pixel: 1.0, pointer: None, tool_values: &NOTHING, tool: None }
    }
}

/// An input of a node on one frame: the node, the name of the input, and the frame.
type Key = (Id, String, i32);
/// A value that was asked for already, and what went wrong on the way. Whoever
/// asks again gets the problems as well, or they would only show once.
struct Answer {
    data: Option<Data>,
    problems: BTreeSet<Problem>,
}
type Found = HashMap<Key, Answer>;
/// The frame that things are asked for on a frame of the scene. See `Walker::shown`.
#[derive(Default)]
pub(crate) struct Asked {
    pub frames: HashMap<(Id, i32), i32>,
    pub pictures: HashMap<Option<Id>, crate::compile::Pictures>,
}

/// Values that inputs had in recent scenes. A spring asks for every frame before
/// this one, so they are kept for as long as the scene doesn't change.
#[derive(Default)]
pub(crate) struct Known(Vec<(Scene, Found, Asked)>);

impl Known {
    /// A stroke that is being drawn has a scene of its own, so keep a few.
    fn of(&mut self, scene: &Scene) -> &mut (Scene, Found, Asked) {
        let i = self.0.iter().position(|k| k.0.is_same(scene)).unwrap_or_else(|| {
            self.0.truncate(2);
            self.0.push((scene.clone(), Found::new(), Asked::default()));
            self.0.len() - 1
        });
        self.0.swap(0, i);
        &mut self.0[0]
    }
    pub fn asked(&mut self, scene: &Scene) -> &mut Asked {
        &mut self.of(scene).2
    }
    pub fn forget(&mut self) {
        self.0.clear();
    }
}

/// Limits that only a broken or extreme scene can reach.
const MAX_DEPTH: u32 = 200;
const MAX_STEPS: u32 = 100_000;

pub(crate) struct Walker<'a> {
    scene: &'a Scene,
    registry: &'a Registry,
    shapes: &'a mut Shapes,
    /// What feeds each thing, front to back.
    inputs: BTreeMap<&'a Id, Vec<&'a Id>>,
    /// The layer of everything that has a block.
    layers: BTreeMap<&'a Id, &'a Id>,
    /// What a block places that something is in, also in a group inside of that.
    within: BTreeMap<&'a Id, &'a Id>,
    /// The layers in a group that a block places, which go by its time.
    inner: BTreeSet<&'a Id>,
    /// The other wires that end at each thing.
    values: BTreeMap<&'a Id, Vec<&'a Wire>>,
    colors: Swatches<'a>,
    known: &'a mut Found,
    /// Inputs that are being worked out, to notice loops.
    asking: Vec<Key>,
    /// Left out of the picture, as a setting of the view.
    bypassed: &'a HashSet<Id>,
    /// The node whose own tool is being used.
    tool: Option<&'a (Id, String)>,
    steps: u32,
    pub live: Option<Live>,
    /// Shows only the drawings on these layers.
    pub only: Option<&'a HashSet<&'a Id>>,
    /// See `Compiler::set_editing`.
    editing: Option<&'a BTreeMap<String, bool>>,
    files: Files<'a>,
    pub problems: BTreeSet<Problem>,
    /// Whether any node takes its input from another frame. Without one, everything is
    /// on the same frame.
    retimes: bool,
}

/// What nodes with files need to know.
#[derive(Clone, Copy)]
pub(crate) struct Files<'a> {
    pub media: Option<&'a dyn Media>,
    pub page: [f32; 2],
    pub rate: [u32; 2],
}

/// Everything a walk needs besides the scene.
pub(crate) struct Tools<'a> {
    pub registry: &'a Registry,
    pub shapes: &'a mut Shapes,
    pub known: &'a mut Known,
    pub bypassed: &'a HashSet<Id>,
    pub tool: Option<&'a (Id, String)>,
    pub editing: Option<&'a BTreeMap<String, bool>>,
    pub colors: Swatches<'a>,
    pub files: Files<'a>,
}

impl<'a> Walker<'a> {
    pub fn new(scene: &'a Scene, tools: Tools<'a>) -> Walker<'a> {
        let Tools { registry, shapes, known, bypassed, tool, editing, colors, files } = tools;
        let mut values: BTreeMap<&Id, Vec<&Wire>> = BTreeMap::new();
        for wire in scene.wires.values().filter(|w| !w.is_image()) {
            values.entry(&wire.to).or_default().push(wire);
        }
        let layers = layers(scene);
        let (mut within, mut inner) = (BTreeMap::new(), BTreeSet::new());
        for places in layers.keys().filter(|id| scene.groups.contains_key(**id)) {
            let mut stack = vec![*places];
            while let Some(group) = stack.pop().and_then(|id| scene.groups.get(id)) {
                for id in group.nodes.iter().chain(&group.rows).filter(|id| !layers.contains_key(*id)) {
                    if scene.layers.contains_key(id) {
                        inner.insert(id);
                    }
                    if within.insert(id, *places).is_none() && scene.groups.contains_key(id) {
                        stack.push(id);
                    }
                }
            }
        }
        let retimes = retimers(scene, registry).next().is_some();
        let mut walker = Walker {
            retimes,
            scene,
            registry,
            shapes,
            inputs: inputs(scene),
            layers,
            within,
            inner,
            values,
            colors,
            known: &mut known.of(scene).1,
            asking: vec![],
            bypassed,
            tool,
            steps: 0,
            live: None,
            only: None,
            editing,
            files,
            problems: BTreeSet::new(),
        };
        walker.check_values();
        walker
    }

    /// Reports wires that can't carry anything.
    fn check_values(&mut self) {
        let scene = self.scene;
        let nodes = |id: &Id| -> Vec<&'a Node> { scene.nodes.get(id).into_iter().map(|n| &**n).collect() };
        for (id, wire) in scene.wires.iter().filter(|(_, w)| !w.is_image()) {
            let installed = |n: &&Node| self.registry.get(&n.kind, n.kind_version).is_some();
            let (from, to) = (nodes(&wire.from), nodes(&wire.to));
            if !from.iter().chain(&to).all(installed) {
                continue;
            }
            let Some(input) = to.iter().find_map(|n| self.registry.input_type(n, &wire.socket)) else {
                self.problems.insert(Problem::new(id, format!("no node has an input called \"{}\"", wire.socket)));
                continue;
            };
            let output = if wire.output == IMAGE {
                Some(ValueType::Image)
            } else if from.is_empty() && wire.output == TIMING {
                Some(ValueType::Timing)
            } else { from.iter().find_map(|n| self.registry.output_type(n, &wire.output)) };
            if !output.is_some_and(|o| input.accepts(o)) {
                self.problems.insert(Problem::new(id, format!("\"{}\" can't be connected to \"{}\"", wire.output, wire.socket)));
            }
        }
    }

    /// Every row in timeline order, front to back.
    pub fn order(&self) -> BTreeMap<&'a Id, usize> {
        timeline_order(self.scene)
    }

    /// Everything visible on a frame, front to back.
    pub fn frame(&mut self, frame: i32) -> Vec<Item> {
        self.steps = 0;
        let root = Id::root();
        let Some((root, _)) = self.scene.groups.get_key_value(&root) else { return vec![] };
        sorted(self.output(root, frame, 0))
    }

    /// What something shows.
    fn output(&mut self, id: &'a Id, frame: i32, depth: u32) -> Vec<Item> {
        self.steps += 1;
        if depth > MAX_DEPTH || self.steps > MAX_STEPS {
            self.problems.insert(Problem::new(&self.scene.info.id, "the graph is too large or contains a loop"));
            return vec![];
        }
        let scene = self.scene;
        let bypassed = self.bypassed.contains(id) || self.layers.get(id).is_some_and(|l| self.bypassed.contains(*l));
        // Something on a layer only shows in its blocks.
        if let Some(layer) = self.layers.get(id).copied() {
            let place = self.placed(id, frame);
            let mut items = if place.is_some() && scene.groups.contains_key(id) {
                if bypassed { vec![] } else { self.group(id, frame, depth) }
            } else {
                // Effects on one layer that are active together follow each other.
                let chain = self.chain(id, frame);
                let before = chain.iter().position(|c| *c == id).and_then(|i| chain[..i].last().copied());
                let frame = self.input_frame(id, frame);
                let input = match before {
                    Some(before) => {
                        let z = scene.layers[layer].z;
                        let input = self.output(before, frame, depth + 1);
                        // The depth of the layer only counts once.
                        input.into_iter().map(|i| Item { z: i.z.saturating_sub(z), ..i }).collect()
                    }
                    None => self.wired(id, frame, depth),
                };
                match place {
                    Some(place) if !bypassed => self.node(id, place, input, depth),
                    // An effect that isn't active, or is bypassed, has no effect.
                    _ if scene.nodes.get(id).is_some_and(|n| !n.draws()) => input,
                    _ => vec![],
                }
            };
            let z = scene.layers[layer].z;
            items.iter_mut().for_each(|i| i.z = i.z.saturating_add(z));
            return items;
        }
        if scene.groups.contains_key(id) {
            return if bypassed { vec![] } else { self.group(id, frame, depth) };
        }
        let from = self.input_frame(id, frame);
        let input = self.wired(id, from, depth);
        match self.place_of(id, frame) {
            Some(place) => self.node(id, place, input, depth),
            // Its drawing isn't on this frame.
            None if scene.nodes.get(id).is_some_and(|n| !n.draws()) => input,
            None => vec![],
        }
    }

    /// The frame that a node takes its input from, given its own.
    fn input_frame(&mut self, id: &'a Id, frame: i32) -> i32 {
        if !self.retimes || self.bypassed.contains(id) {
            return frame;
        }
        let Some(node) = self.scene.nodes.get(id) else { return frame };
        let retimes = self.registry.get(&node.kind, node.kind_version).is_some_and(|k| k.role() == Role::Retime);
        let Some(place) = self.place_of(id, frame).filter(|p| retimes && (p.block.is_some() || node.always_active != Some(false))) else { return frame };
        self.eval(id, place, View::default(), CelShapes::none(), |node, eval| node.input_frame(eval)).unwrap_or(frame)
    }

    /// Where a node is on a frame: in its own block, or else in that of the group it is
    /// in. Without either, it goes by the scene. `None` if the block isn't there.
    fn place_of(&self, id: &Id, frame: i32) -> Option<Place<'a>> {
        match self.within.get(id) {
            _ if self.layers.contains_key(id) => self.placed(id, frame),
            Some(places) => self.placed(places, frame),
            None => Some(self.free_place(id, frame)),
        }
    }

    /// Where something with a block is on a frame, if it is active there.
    fn placed(&self, id: &Id, frame: i32) -> Option<Place<'a>> {
        let (_, layer) = self.layers.get_key_value(id)?;
        // This is asked for everything on every frame, so it doesn't look for the layer.
        let active = if self.inner.contains(layer) { self.scene.active_place(id, frame) } else { self.scene.place_at(layer, id, frame) }?;
        Some(Place { block: Some(active.block), layer: Some(layer), local: active.local, frame })
    }

    /// Where a node without a block is. One that shows drawings is where the Brush
    /// node is that it gets its timing from.
    fn free_place(&self, id: &Id, frame: i32) -> Place<'a> {
        match self.scene.follows(id, frame) {
            Some((layer, active)) => Place { block: Some(active.block), layer: Some(layer), local: active.local, frame },
            None => Place::plain(frame),
        }
    }

    /// Whether a node leaves its input as it is on a frame.
    fn passes(&self, id: &Id, frame: i32) -> bool {
        let Some(node) = self.scene.nodes.get(id) else { return false };
        let layer = self.layers.get(id);
        let idle = if layer.is_some() { self.placed(id, frame).is_none() } else { node.always_active == Some(false) };
        idle || self.bypassed.contains(id) || layer.is_some_and(|l| self.bypassed.contains(*l))
    }

    /// The effects on a layer that do the same job as this one and are active on the
    /// same frame, in order. The ones that are always active come before the one
    /// that has its block there.
    fn chain(&self, id: &'a Id, frame: i32) -> Vec<&'a Id> {
        let scene = self.scene;
        let effect = |id: &Id| scene.nodes.get(id).is_some_and(|n| !n.draws()) && self.inputs.contains_key(id);
        let Some(layer) = self.layers.get(id).copied().filter(|_| effect(id)) else { return vec![id] };
        let placed = scene.placed_on(layer);
        if placed.len() < 2 || self.passes(id, frame) {
            return vec![id];
        }
        let beside = |o: &Id| self.inputs.get(o) == self.inputs.get(id) && self.inputs.values().all(|from| from.contains(&o) == from.contains(&id));
        let mut all: Vec<&Id> = placed.into_iter().filter(|o| *o == id || effect(o) && !self.passes(o, frame) && beside(o)).collect();
        let shown = scene.active_block(layer, frame).map(|a| &a.block.places);
        all.sort_by_key(|o| Some(*o) == shown);
        all
    }

    fn wired(&mut self, id: &Id, frame: i32, depth: u32) -> Vec<Item> {
        let from = self.inputs.get(id).cloned().unwrap_or_default();
        self.gather(from, frame, depth)
    }

    /// What several things show together. A drawing can go through one effect on
    /// some frames, and through another one on others. An effect that has nothing
    /// to do then only passes on what doesn't get here in another way.
    fn gather(&mut self, from: Vec<&'a Id>, frame: i32, depth: u32) -> Vec<Item> {
        if depth > MAX_DEPTH {
            self.problems.insert(Problem::new(&self.scene.info.id, "the graph is too large or contains a loop"));
            return vec![];
        }
        // Only the last of several effects that follow each other is asked.
        let last = |id: &&'a Id| {
            let chain = self.chain(id, frame);
            let after = chain.iter().position(|c| c == id).map_or(0, |i| i + 1);
            !chain[after..].iter().any(|c| from.contains(c))
        };
        let from: Vec<&Id> = if from.len() > 1 { from.iter().copied().filter(last).collect() } else { from };
        let passing: Vec<bool> = from.iter().map(|id| from.len() > 1 && self.passes(id, frame)).collect();
        let mut here: BTreeSet<&Id> = BTreeSet::new();
        for (id, _) in from.iter().zip(&passing).filter(|(_, p)| !**p) {
            here.insert(id);
            if self.scene.nodes.contains_key(*id) {
                here.extend(self.inputs.get(*id).into_iter().flatten());
            }
        }
        let mut items = vec![];
        for (id, passing) in from.into_iter().zip(passing) {
            if !passing {
                items.extend(self.output(id, frame, depth + 1));
                continue;
            }
            let new: Vec<&Id> = self.inputs.get(id).into_iter().flatten().copied().filter(|i| here.insert(i)).collect();
            let z = self.layers.get(id).map_or(0, |l| self.scene.layers[*l].z);
            let through = self.gather(new, frame, depth + 1);
            items.extend(through.into_iter().map(|i| Item { z: i.z.saturating_add(z), ..i }));
        }
        items
    }

    fn group(&mut self, id: &'a Id, frame: i32, depth: u32) -> Vec<Item> {
        let group = &self.scene.groups[id];
        let mut items = self.wired(id, frame, depth);
        items.iter_mut().for_each(|i| i.z = i.z.saturating_add(group.z));
        items
    }

    /// What is connected to a node's second picture, as one. It is empty if
    /// nothing is.
    fn matte(&mut self, id: &'a Id, place: Place<'a>, depth: u32) -> Expr {
        let from: Vec<&'a Id> = self.value_wires(id).filter(|w| w.socket == MATTE && w.output == IMAGE).map(|w| &w.from).collect();
        // It counts in full, even where only some layers are drawn.
        let only = self.only.take();
        let items = self.gather(from, place.frame, depth);
        self.only = only;
        flatten(items).map_or(Expr::Flat(vec![]), |i| i.expr)
    }

    fn node(&mut self, id: &'a Id, place: Place<'a>, input: Vec<Item>, depth: u32) -> Vec<Item> {
        // Something that is left out shouldn't ask for its files.
        let drawn = place.layer.filter(|_| self.scene.nodes.get(id).is_some_and(|n| n.draws()));
        let role = self.scene.nodes.get(id).and_then(|n| self.registry.get(&n.kind, n.kind_version)).map(|k| k.role());
        if role == Some(Role::Source) && self.only.is_some_and(|only| drawn.is_none_or(|l| !only.contains(l))) {
            return vec![];
        }
        let Some((kind, values, live)) = self.evaluate(id, place) else { return input };
        for value in &values {
            if let GpuValue::Picture(Picture { problem: Some(problem), .. }) = value {
                self.problems.insert(Problem::new(id, problem.clone()));
            }
        }
        let matte = self.registry.types[kind].takes_matte().then(|| Box::new(self.matte(id, place, depth)));
        let with = |values, input| Expr::Node { kind, values, live: live.clone(), input, matte: matte.clone() };
        match self.registry.types[kind].role() {
            Role::Value => vec![],
            Role::Source => {
                let mut values = values;
                if self.scene.nodes[id].draws() && self.shown_elsewhere(id) {
                    // It stays with nothing in it, so that drawing needs no other shader.
                    values.iter_mut().filter(|v| matches!(v, GpuValue::Shapes(_))).for_each(|v| *v = GpuValue::Shapes(Arc::default()));
                }
                vec![Item { z: 0, layer: place.layer.cloned(), expr: with(values, None) }]
            }
            Role::PerLayer | Role::Retime => {
                let each = |i: Item| Item { expr: with(values.clone(), Some(Box::new(i.expr))), ..i };
                input.into_iter().map(each).collect()
            }
            Role::Composite => {
                let flat = |(key, v): &(String, Value)| key == "flatten" && v.as_bool() == Ok(true);
                if self.scene.nodes[id].params.iter().any(flat) { flatten(input).into_iter().collect() } else { input }
            }
            Role::Flatten => {
                let one = flatten(input).map(|i| Item { expr: with(values, Some(Box::new(i.expr))), ..i });
                one.into_iter().collect()
            }
        }
    }

    /// Whether another node shows the strokes of this one instead.
    fn shown_elsewhere(&self, id: &Id) -> bool {
        let shows = |to: &Id| {
            let kind = self.scene.nodes.get(to).and_then(|n| self.registry.get(&n.kind, n.kind_version));
            kind.is_some_and(|k| k.shows_strokes()) && !self.bypassed.contains(to) && self.scene.wires.values().any(|w| w.is_image() && w.from == *to)
        };
        self.scene.wires.values().any(|w| w.from == *id && w.output == cmd::STROKES && shows(&w.to))
    }

    /// Works out a node's values. If it shows the live stroke, also returns the
    /// values for that stroke alone. A node that can't be used is reported, and
    /// has no effect.
    fn evaluate(&mut self, id: &'a Id, place: Place<'a>) -> Option<(usize, Vec<GpuValue>, Option<Vec<GpuValue>>)> {
        if self.bypassed.contains(id) {
            return None;
        }
        let node = self.scene.nodes.get(id)?;
        // Without a block, only the graph has it.
        if node.always_active == Some(false) && place.block.is_none() {
            return None;
        }
        let Some(kind) = self.registry.find(&node.kind, node.kind_version) else {
            self.problems.insert(Problem::new(id, format!("{}@{} is not installed", node.kind, node.kind_version)));
            return None;
        };
        if self.editing.is_none() && self.registry.types[kind].editor_only(&node.params) {
            return None;
        }
        let cel = self.cel(id, node, place);
        let shapes = cel.map(|(id, cel)| self.shapes.of(id, cel, node.own.as_deref())).unwrap_or_default();
        let registered = &self.registry.types[kind];
        let fits = |values: &[GpuValue]| values.iter().map(GpuValue::kind).eq(registered.params().iter().map(|p| p.1));
        let wrong = || Problem::new(id, format!("{} returned the wrong values", node.kind));
        let values = self.eval(id, place, View::default(), &shapes, |node, eval| node.evaluate(eval))?;
        if !fits(&values) {
            self.problems.insert(wrong());
            return None;
        }
        let live = match (&self.live, cel) {
            (Some(live), Some((id, _))) if live.cel == *id && live.own == node.own => Some(live.shapes.clone()),
            _ => None,
        };
        let shown = |v: &GpuValue| matches!(v, GpuValue::Shapes(set) if !set.shapes().is_empty());
        let live = live.and_then(|shapes| self.eval(id, place, View::default(), &shapes, |node, eval| node.evaluate(eval)));
        // The finished strokes still show.
        if live.as_ref().is_some_and(|values| !fits(values)) {
            self.problems.insert(wrong());
            return Some((kind, values, None));
        }
        Some((kind, values, live.filter(|values| values.iter().any(shown))))
    }

    /// The cel that a stroke or fill node shows.
    fn cel(&self, id: &Id, node: &Node, place: Place<'a>) -> Option<(&'a Id, &'a Arc<studio_model::Cel>)> {
        let scene = self.scene;
        let shown = match place.block {
            _ if !node.draws() => None,
            Some(block) => scene.cel_of(block, place.local, place.frame),
            None => scene.free_cel(id, place.frame),
        };
        scene.cels.get_key_value(shown?)
    }

    /// Lets a node look at its values and inputs.
    pub fn eval<R>(&mut self, id: &'a Id, place: Place<'a>, view: View, shapes: &CelShapes, f: impl FnOnce(&NodeKind, &Eval) -> R) -> Option<R> {
        let node = self.scene.nodes.get(id)?;
        let kind = self.registry.get(&node.kind, node.kind_version)?;
        let picked = kind.settings().iter().filter(|s| matches!(s.input, Input::Peg { seen_from } if node.params.iter().any(|p| p.0 == s.name) || self.value_wires(id).any(|w| w.socket == seen_from)));
        let wired: Vec<&str> = self.value_wires(id).map(|w| &*w.socket).chain(picked.map(|s| s.name)).collect();
        let tool = view.tool.or(self.tool.filter(|t| t.0 == *id).map(|t| &*t.1));
        // Only tools need these.
        let pegs = tool.zip(place.layer).map_or(vec![], |(_, layer)| cmd::pegs_on(self.scene, layer));
        let (shown, colors, editing, scene) = (self.cel(id, node, place), self.colors, self.editing, self.scene);
        // A fill goes by the strokes of the node that it gets its timing from.
        let brush = self.value_wires(id).filter(|w| w.socket == TIMING && w.output == TIMING).filter_map(|w| scene.nodes.get(&w.from).filter(|n| n.draws()));
        let brush = brush.min_by_key(|n| !(n.drawing.is_some() && place.block.is_some_and(|b| scene.drawing_of(&b.places) == n.drawing.as_ref())));
        let brush = brush.and_then(|n| n.own.as_deref());
        let files = self.files;
        let walker = RefCell::new(self);
        let ask = |name: &str, frames: RangeInclusive<i32>| {
            let mut walker = walker.borrow_mut();
            frames.map(|frame| walker.input(id, name, frame)).collect()
        };
        let mut eval = Eval::new(&node.params, Host {
            shapes,
            keys: &node.keys,
            settings: kind.settings(),
            looped: place.block.and_then(Block::repeats),
            cel: shown.map(|c| c.1),
            cel_id: shown.map(|c| c.0),
            own: node.own.as_deref(),
            brush,
            tool_values: view.tool_values,
            colors: Some(colors),
            wired: &wired,
            ask: Some(&ask),
            pegs: &pegs,
            view: editing,
            scene: Some(scene),
            media: files.media,
        });
        eval.time = place.local as f32;
        eval.frame = place.frame;
        eval.from = place.block.map_or(0, |b| b.from);
        eval.page = files.page;
        eval.rate = files.rate;
        eval.unit = view.unit;
        eval.scale = view.scale;
        eval.pixel = view.pixel;
        eval.tool = tool;
        eval.pointer = view.pointer;
        Some(f(kind, &eval))
    }

    /// The wires with values for a node.
    fn value_wires(&self, id: &Id) -> impl Iterator<Item = &'a Wire> + use<'a> {
        self.values.get(id).cloned().unwrap_or_default().into_iter()
    }

    /// What an input has on a frame.
    fn input(&mut self, id: &'a Id, name: &str, frame: i32) -> Option<Data> {
        let key = (id.clone(), name.to_string(), frame);
        if let Some(found) = self.known.get(&key) {
            self.problems.extend(found.problems.iter().cloned());
            return found.data.clone();
        }
        if self.asking.contains(&key) || self.asking.len() > MAX_DEPTH as usize {
            self.problems.insert(Problem::new(id, format!("\"{name}\" depends on itself")));
            return None;
        }
        self.asking.push(key.clone());
        let before = std::mem::take(&mut self.problems);
        let data = self.find_input(id, name, frame).filter(Data::is_valid);
        let problems = std::mem::replace(&mut self.problems, before);
        self.problems.extend(problems.iter().cloned());
        self.asking.pop();
        // Colors can change without the scene changing.
        if !matches!(data, Some(Data::Color(_))) {
            self.known.insert(key, Answer { data: data.clone(), problems });
        }
        data
    }

    fn find_input(&mut self, id: &'a Id, name: &str, frame: i32) -> Option<Data> {
        let scene = self.scene;
        let node = scene.nodes.get(id)?;
        let kind = self.registry.get(&node.kind, node.kind_version)?;
        // What happened before the node's own block still counts for these.
        let always = matches!(self.registry.input_type(node, name), Some(ValueType::Marks | ValueType::Transformation));
        if self.place_of(id, frame).is_none() && !always {
            return None;
        }
        let wires: Vec<&Wire> = self.value_wires(id).filter(|w| w.socket == name && w.output != cmd::PEGS).collect();
        // A picture brings its pegs, and says where to see them.
        let seen = wires.iter().any(|w| w.output == IMAGE) && self.registry.input_type(node, name) == Some(ValueType::Peg);
        if !wires.is_empty() && !seen {
            let wanted = self.registry.input_type(node, name).filter(|k| *k != ValueType::Image)?;
            // Of several on one layer, the active one has something.
            return wires.into_iter().find_map(|w| self.value(&w.from, &w.output, frame))?.to(wanted);
        }
        let seen_from = match kind.settings().iter().find(|s| s.name == name).map(|s| s.input) {
            _ if seen => name,
            Some(Input::Peg { seen_from }) => seen_from,
            _ => return None,
        };
        let until = self.value_wires(id).filter(|w| w.socket == seen_from).map(|w| &w.from);
        let until = until.min_by_key(|from| self.layers.contains_key(from) && self.placed(from, frame).is_none());
        let chosen = node.params.iter().find(|(key, _)| key == name).and_then(|(_, v)| cmd::read_peg_reference(v));
        let (layer, peg) = chosen.or_else(|| cmd::pegs_in(scene, &self.inputs, until?).into_iter().next())?;
        let found = self.peg(id, &layer, &peg, until, frame);
        match found {
            Ok(peg) => peg.map(Data::Peg),
            Err(e) => {
                self.problems.insert(Problem::new(id, e));
                None
            }
        }
    }

    /// The value of a node's output.
    fn value(&mut self, from: &'a Id, output: &str, frame: i32) -> Option<Data> {
        if self.scene.groups.contains_key(from) {
            // A drawing gives its timing itself, whatever is in it.
            let scene = self.scene;
            let cel = match self.placed(from, frame).filter(|_| output == TIMING) {
                Some(here) => scene.cel_of(here.block?, here.local, frame)?,
                None if output == TIMING => scene.free_cel(self.drawn_in(from)?, frame)?,
                None => return None,
            };
            return Some(Data::Timing(Shown { name: self.scene.cels.get(cel)?.name.as_str().into(), cel: Some(cel.clone()) }));
        }
        let place = self.place_of(from, frame)?;
        match self.eval(from, place, View::default(), CelShapes::none(), |node, eval| checked_output(node, eval, output))? {
            Ok(data) => data,
            Err(e) => {
                self.problems.insert(Problem::new(from, e));
                None
            }
        }
    }

    /// Where a layer's peg shows on a frame: in the output of `until`, or else
    /// in the picture. That goes as far as the nodes that depend on the peg
    /// themselves, so that something can move a drawing by its own peg.
    fn peg(&mut self, user: &'a Id, layer: &Id, name: &str, until: Option<&'a Id>, frame: i32) -> Result<Option<PegValue>, String> {
        let scene = self.scene;
        let missing = || format!("there is no peg called \"{name}\"");
        let (layer, _) = scene.layers.get_key_value(layer).ok_or_else(missing)?;
        if name.is_empty() {
            let first = cmd::pegs_on(scene, layer).into_iter().next().filter(|n| !n.is_empty());
            return first.map_or(Ok(None), |name| self.peg(user, layer, &name, until, frame));
        }
        let Some(active) = scene.active_block(layer, frame) else { return Ok(None) };
        // A drawing without the peg keeps it where it was on the one before.
        let cels: Vec<&Id> = match scene.timed_by(&active.block.places) {
            Some((_, by)) => {
                let until = by.timings().iter().rev().filter_map(studio_model::timing).filter(|(from, _)| *from <= frame);
                until.filter_map(|(_, name)| scene.cel_named(&active.block.places, name)).collect()
            }
            None => active.block.cels.iter().rev().filter(|(start, _)| *start <= active.local).map(|c| &c.1).collect(),
        };
        let found = |own: Option<&'a str>, art: &'a studio_model::Art| Some((own, art.pegs.iter().find(|p| p.name == *name)?.at));
        let in_art = |art: &'a studio_model::Art| found(None, art).or_else(|| art.more.iter().find_map(|(own, art)| found(Some(own), art)));
        let mut pegs = cels.into_iter().filter_map(|cel| in_art(scene.cels.get(cel)?.art.as_ref()?));
        let Some((own, at)) = pegs.next() else {
            return if cmd::pegs_on(scene, layer).iter().any(|p| p == name) { Ok(None) } else { Err(missing()) };
        };
        let group = &active.block.places;
        if !cmd::gives_pegs(scene, group, own, user) {
            return Err(format!("the drawing with \"{name}\" doesn't give its pegs. Connect its Drawing Pegs node to its composite"));
        }
        let Some(node) = self.drawn_in(group) else { return Ok(None) };

        let mut avoid: BTreeSet<&Id> = [user].into();
        let mut stack: Vec<&Id> = avoid.iter().copied().collect();
        while let Some(id) = stack.pop() {
            let next = self.values.values().flatten().filter(|w| w.from == *id).map(|w| &w.to);
            stack.extend(next.filter(|to| avoid.insert(to)).collect::<Vec<_>>());
        }
        let mut steps = vec![];
        self.climb(node, 0, &mut Way::new(frame, Stop { until, avoid }), &mut steps)
            .map_err(|_| if until.is_some() { format!("\"{name}\" isn't in what is connected here") } else { format!("the drawing with \"{name}\" isn't in the picture") })?;
        let registry = self.registry;
        let map = |p: [f32; 2]| {
            steps.iter().try_fold(p, |p, step: &Step| match registry.types[step.kind].to_output(&step.values, p) {
                MapResult::Point(p) if p.iter().all(|n| n.is_finite()) => Some(p),
                _ => None,
            })
        };
        // Nothing to follow where the drawing is folded or cut off.
        let Some(place) = map(at) else { return Ok(None) };
        let side = |d: [f32; 2]| map([at[0] + d[0], at[1] + d[1]]).map(|p| [p[0] - place[0], p[1] - place[1]]);
        let (angle, scale) = match (side([1.0, 0.0]), side([0.0, 1.0])) {
            (Some(x), Some(y)) => (x[1].atan2(x[0]).to_degrees(), (x[0] * y[1] - x[1] * y[0]).abs().sqrt()),
            _ => (0.0, 1.0),
        };
        Ok(Some(PegValue { at: place, angle, scale }))
    }

    /// Whether a node only gives values, and no picture.
    fn makes_values(&self, id: &Id) -> bool {
        self.scene.nodes.get(id).and_then(|n| self.registry.get(&n.kind, n.kind_version)).is_some_and(|k| k.role() == Role::Value)
    }

    /// The first part of a drawing that shows in the picture, given what its block
    /// places.
    fn drawn_in(&self, group: &Id) -> Option<&'a Id> {
        let scene = self.scene;
        // A block can also place a node by itself.
        if let Some((id, _)) = scene.nodes.get_key_value(group).filter(|(_, n)| n.drawing.is_some()) {
            return Some(id);
        }
        let all = scene.nodes_in(group);
        let drawn = || all.iter().copied().filter(|n| scene.nodes.get(n).is_some_and(|n| n.drawing.is_some()));
        let shows = |id: &&Id| scene.wires.values().any(|w| w.is_picture() && w.from == **id);
        drawn().find(shows).or_else(|| drawn().next())
    }

    /// The nodes between a layer's drawing and the scene's output, starting at
    /// the drawing. For an effect, they start after it, and for a node inside
    /// the drawing, after that. Takes the first route that works if there are several.
    /// `frame` is the one that the scene shows.
    pub fn route(&mut self, layer: &Id, inside: Option<&Id>, frame: i32) -> Result<Vec<Step>, String> {
        let scene = self.scene;
        let (scene_frame, frame) = (frame, self.shown(inside.unwrap_or(layer), frame));
        // A layer stands for what it shows.
        let shown = match scene.layers.get_key_value(layer) {
            Some((layer, _)) => scene.active_block(layer, frame).map(|a| &a.block.places).or(scene.placed_on(layer).first().copied()),
            // One without a picture that is only in the graph, such as the pegs, works on
            // the drawing around it.
            None => {
                let drawn = || self.drawn_in(scene.whole(layer)).filter(|_| self.makes_values(layer) && scene.layer_of(scene.whole(layer)).is_none());
                scene.nodes.get_key_value(layer).map(|(id, node)| if node.draws() { drawn().unwrap_or(id) } else { id })
            }
        };
        // A new drawing on an empty layer will go to the composite.
        let next = || cmd::composite(scene, &cmd::parent(scene, layer)?).and_then(|id| scene.nodes.get_key_value(&id)).map(|(id, _)| id);
        let Some(id) = shown.or_else(next) else { return Err("this layer does not exist".into()) };
        if self.bypassed.contains(layer) || self.bypassed.contains(id) {
            return Err("this layer is bypassed".into());
        }
        let mut steps = vec![];
        // Pegs that aren't in a drawing are where the strokes are.
        if let Some(places) = scene.follows(id, frame).map(|f| &f.1.block.places).filter(|_| self.makes_values(id))
            && let Some((layer, _)) = scene.layers.get_key_value(scene.layer_of(places).unwrap_or(places))
        {
            return self.route(layer, None, scene_frame);
        }
        if inside.is_none() && self.makes_values(id) {
            // Its values count where they are used. Nothing uses the picture
            // itself, so without that, it is about the finished one.
            let users: Vec<&Id> = scene.wires.values().filter(|w| w.from == *id && !w.is_picture()).map(|w| &w.to).filter(|to| !self.makes_values(to)).collect();
            for user in users {
                if self.climb(user, 0, &mut Way::new(scene_frame, None), &mut steps).is_ok() {
                    return Ok(steps);
                }
                steps.clear();
            }
            return Ok(steps);
        }
        let placed = self.placed(id, frame).and_then(|_| {
            match inside {
                Some(node) => {
                    let node = scene.nodes.get_key_value(node).map(|(id, _)| id).filter(|n| *n == id || self.within.get(*n) == Some(&id))?;
                    // One without a picture, such as the pegs, works on the drawing.
                    Some(if self.makes_values(node) { self.drawn_in(id).unwrap_or(node) } else { node })
                }
                None => self.drawn_in(id),
            }
        });
        if inside.is_some() && placed.is_none() {
            return Err("this node isn't used on this frame".into());
        }
        self.climb(placed.unwrap_or(id), 0, &mut Way::new(scene_frame, None), &mut steps)?;
        Ok(steps)
    }

    /// The frame that something is asked for while the scene shows `frame`. That is an
    /// earlier one before a node that holds it. What isn't in the picture, and has no
    /// values that something in it uses, is on the frame of the scene.
    pub fn shown(&mut self, id: &Id, frame: i32) -> i32 {
        let scene = self.scene;
        if !self.retimes {
            return frame;
        }
        self.steps = 0;
        let mut way = Way::new(frame, None);
        if let Some((layer, _)) = scene.layers.get_key_value(id) {
            // It goes by the block that shows, which can be another one than the scene
            // would have on this frame.
            let mut first = None;
            for places in scene.active_block(layer, frame).map(|a| &a.block.places).into_iter().chain(scene.placed_on(layer)) {
                let Some(at) = self.own_frame(places, &mut way) else { continue };
                if scene.active_block(layer, at).is_some_and(|a| a.block.places == *places) {
                    return at;
                }
                first.get_or_insert(at);
            }
            if let Some(at) = first {
                return at;
            }
            // A new drawing will go to the composite.
            let next = cmd::parent(scene, layer).and_then(|g| cmd::composite(scene, &g)).and_then(|id| scene.nodes.get_key_value(&id));
            return next.and_then(|(id, _)| Some((id, self.own_frame(id, &mut way)?))).map_or(frame, |(id, at)| self.input_frame(id, at));
        }
        let id = scene.nodes.get_key_value(id).map(|n| n.0).or_else(|| scene.groups.get_key_value(id).map(|g| g.0));
        id.and_then(|id| self.own_frame(id, &mut way)).unwrap_or(frame)
    }

    /// The frame that a node or group itself is asked for, if it is on the way.
    fn own_frame(&mut self, id: &'a Id, way: &mut Way<'a>) -> Option<i32> {
        let Some(after) = self.asked(id, 0, way) else {
            // Values are for the nodes that use them, on their frames.
            if way.values.contains(id) || way.stop.until.is_some() {
                return None;
            }
            way.values.insert(id);
            let scene = self.scene;
            let users: Vec<&'a Id> = scene.wires.values().filter(|w| w.from == *id && !w.is_picture()).map(|w| &w.to).collect();
            return users.into_iter().find_map(|user| self.own_frame(user, way));
        };
        // Effects that follow each other on its layer.
        let chain = self.chain(id, after);
        let own = chain.iter().position(|c| *c == id).map_or(chain.len(), |i| i + 1);
        Some(chain[own..].iter().rev().fold(after, |at, c| self.input_frame(c, at)))
    }

    /// The frame that the output of something is asked for, at the end of the effects
    /// that follow each other on its layer. `None` if it isn't on the way.
    fn asked(&mut self, id: &'a Id, depth: u32, way: &mut Way<'a>) -> Option<i32> {
        self.steps += 1;
        if way.stop.until == Some(id) || way.stop.until.is_none() && *id == Id::root() {
            return Some(way.frame);
        }
        if let Some(known) = way.known.get(id) {
            return *known;
        }
        if depth > MAX_DEPTH || self.steps > MAX_STEPS {
            return None;
        }
        // For a loop.
        way.known.insert(id, None);
        let mut best = None;
        for (to, through) in self.ways(id) {
            let found = if way.stop.avoid.contains(to) && way.stop.until.is_none() {
                Some((way.frame, false))
            } else {
                self.asked_past(to, through, depth, way)
            };
            let Some((frame, passes)) = found else { continue };
            // The way through what is active comes first.
            let rank = (!through, passes);
            if best.is_none_or(|(before, _)| rank < before) {
                best = Some((rank, frame));
            }
        }
        let found = best.map(|b| b.1);
        way.known.insert(id, found);
        found
    }

    /// The frame that is asked for before something that comes next on the way, and
    /// whether that does nothing there.
    fn asked_past(&mut self, to: &'a Id, through: bool, depth: u32, way: &mut Way<'a>) -> Option<(i32, bool)> {
        // It can end between effects that follow each other.
        let ends = way.stop.until.filter(|_| through).filter(|end| self.layers.contains_key(to) && self.chain(to, way.frame).contains(end));
        let after = if ends.is_some() { way.frame } else { self.asked(to, depth + 1, way)? };
        let passes = self.passes(to, after);
        if !through || self.scene.groups.contains_key(to) {
            return Some((after, passes));
        }
        let mut chain = if passes { vec![to] } else { self.chain(to, after) };
        chain.truncate(ends.and_then(|end| chain.iter().position(|c| *c == end)).map_or(chain.len(), |i| i + 1));
        Some((chain.into_iter().rev().fold(after, |at, c| self.input_frame(c, at)), passes))
    }

    /// Where the picture of something goes, and whether it goes through that. Something
    /// can also be seen by what it cuts out of something else.
    fn ways(&self, id: &Id) -> Vec<(&'a Id, bool)> {
        let all = || self.scene.wires.values().map(|w| &**w).filter(|w| w.from == *id && w.is_picture());
        all().filter(|w| w.is_image()).map(|w| (&w.to, true)).chain(all().filter(|w| !w.is_image()).map(|w| (&w.to, false))).collect()
    }

    /// Collects the nodes from something up to where the way ends, each with its values
    /// on the frame that it is asked for.
    fn climb(&mut self, id: &'a Id, depth: u32, way: &mut Way<'a>, steps: &mut Vec<Step>) -> Result<(), String> {
        self.steps += 1;
        if way.stop.until == Some(id) || way.stop.until.is_none() && *id == Id::root() {
            return Ok(());
        }
        if depth > MAX_DEPTH || self.steps > MAX_STEPS {
            return Err("the graph is too large or contains a loop".into());
        }
        let scene = self.scene;
        let mut failure = "this layer isn't connected to the picture".to_string();
        let mut ways = vec![];
        for (to, through) in self.ways(id) {
            // Without a node that holds pictures, this is the same everywhere.
            let ends = way.stop.until.filter(|end| self.retimes && through && self.layers.contains_key(to) && self.chain(to, way.frame).contains(end));
            let frame = if self.retimes && ends.is_none() { self.asked(to, 0, way).unwrap_or(way.frame) } else { way.frame };
            ways.push((to, through, frame));
        }
        // The way through what is active comes first.
        ways.sort_by_key(|(to, through, frame)| (!through, self.passes(to, *frame)));
        for (to, through, frame) in ways {
            if way.stop.avoid.contains(to) && way.stop.until.is_none() {
                return Ok(());
            }
            let before = steps.len();
            let mut next = to;
            let mut nodes: Vec<(&'a Id, Place<'a>)> = vec![];
            if scene.groups.contains_key(to) {
                // This is the output of the group that it is in.
            } else if self.layers.contains_key(to) {
                if !self.passes(to, frame) {
                    let mut chain = if through { self.chain(to, frame) } else { vec![to] };
                    // It may only go as far as one of them.
                    let end = chain.iter().position(|c| way.stop.until == Some(*c)).map_or(chain.len(), |i| i + 1);
                    chain.truncate(end);
                    next = chain.last().copied().unwrap_or(to);
                    let mut at = frame;
                    for id in chain.into_iter().rev() {
                        nodes.extend(self.placed(id, at).map(|place| (id, place)));
                        at = self.input_frame(id, at);
                    }
                    nodes.reverse();
                }
            } else {
                nodes.extend(self.place_of(to, frame).map(|place| (to, place)));
            }
            for (node, place) in nodes.into_iter().filter(|_| through) {
                if let Some((kind, values, _)) = self.evaluate(node, place) {
                    steps.push(Step { kind, values });
                }
            }
            match self.climb(next, depth + 1, way, steps) {
                Ok(()) => return Ok(()),
                Err(e) => failure = e,
            }
            steps.truncate(before);
        }
        Err(failure)
    }

    /// The frame that a node takes its input from on a frame of the scene.
    pub fn input_on(&mut self, id: &Id, frame: i32) -> i32 {
        let at = self.shown(id, frame);
        self.scene.nodes.get_key_value(id).map_or(at, |(id, _)| self.input_frame(id, at))
    }

    /// For each frame, the first one that shows the same picture of something. Without
    /// anything, that is of all drawings together.
    pub fn pictures(&mut self, of: Option<&Id>) -> Vec<i32> {
        let holds: Vec<&'a Id> = retimers(self.scene, self.registry).collect();
        // Everything before one of them.
        let mut held: BTreeSet<&Id> = BTreeSet::new();
        let mut stack = holds.clone();
        while let Some(id) = stack.pop() {
            stack.extend(self.inputs.get(id).into_iter().flatten().copied().filter(|i| held.insert(*i)));
        }
        let source = |n: &Node| self.registry.get(&n.kind, n.kind_version).is_some_and(|k| k.role() == Role::Source);
        // A source that nothing holds can change on every frame.
        let used = |id: &&'a Id| self.inputs.values().any(|from| from.contains(id));
        let free = self.scene.nodes.iter().any(|(id, n)| source(n) && !held.contains(id) && used(&id));
        let mut out: Vec<i32> = vec![];
        let mut before = None;
        for frame in 0..self.scene.info.length.max(0) {
            let key: Vec<i32> = match of {
                Some(id) => vec![self.shown(id, frame)],
                None if free => vec![frame],
                None => holds.iter().map(|id| self.input_on(id, frame)).collect(),
            };
            let same = before.as_ref() == Some(&key);
            out.push(if same { out[out.len() - 1] } else { frame });
            before = Some(key);
        }
        out
    }
}

/// The nodes that take their input from another frame.
pub(crate) fn retimers<'a>(scene: &'a Scene, registry: &'a Registry) -> impl Iterator<Item = &'a Id> {
    // This is asked often, and there are few such types.
    let kinds: Vec<(&str, u32)> = registry.types().filter(|t| t.role() == Role::Retime).map(|t| (t.id(), t.version())).collect();
    scene.nodes.iter().filter(move |(_, n)| kinds.iter().any(|k| *k == (&*n.kind, n.kind_version))).map(|(id, _)| id)
}

/// Where to stop on the way to the picture.
#[derive(Default)]
struct Stop<'a> {
    until: Option<&'a Id>,
    avoid: BTreeSet<&'a Id>,
}

/// A way from something to the picture, or to where it stops.
struct Way<'a> {
    stop: Stop<'a>,
    /// The frame at its end.
    frame: i32,
    /// The frames that were worked out already.
    known: BTreeMap<&'a Id, Option<i32>>,
    /// Nodes whose values were looked for.
    values: BTreeSet<&'a Id>,
}

impl<'a> Way<'a> {
    fn new(frame: i32, stop: impl Into<Option<Stop<'a>>>) -> Way<'a> {
        Way { stop: stop.into().unwrap_or_default(), frame, known: BTreeMap::new(), values: BTreeSet::new() }
    }
}

/// Highest z first. Equal depths keep their order.
fn sorted(mut items: Vec<Item>) -> Vec<Item> {
    items.sort_by_key(|i| std::cmp::Reverse(i.z));
    items
}

/// Blends items into one, at the depth of the highest.
fn flatten(items: Vec<Item>) -> Option<Item> {
    let mut items = sorted(items);
    if items.len() < 2 {
        return items.pop();
    }
    Some(Item { z: items[0].z, layer: items[0].layer.clone(), expr: Expr::Flat(items.into_iter().map(|i| i.expr).collect()) })
}
