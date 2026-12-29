//! Walks a scene at one frame and lists what to draw, front to back.

use crate::compile::{CelShapes, Shapes};
use crate::color::Swatches;
use crate::node::{Data, Eval, GpuValue, Input, MapResult, NodeType, PegValue, Registry, Role, ValueType};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use studio_model::json::{Object, Value};
use studio_model::{Block, Effect, IMAGE, Id, MATTE, Node, Problem, Scene, Wire, commands as cmd};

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
        let block = effect.layer.and_then(|l| scene.active_block(l, effect.now)).map(|a| a.block);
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

/// An input of a node on one frame: the node, the layer that places it, the
/// name of the input, and the frame.
type Key = (Id, Option<Id>, String, i32);
/// Values that were asked for already.
type Found = HashMap<Key, Option<Data>>;

/// Values that inputs had in recent scenes. A spring asks for every frame before
/// this one, so they are kept for as long as the scene doesn't change.
#[derive(Default)]
pub(crate) struct Known(Vec<(Scene, Found)>);

impl Known {
    /// A stroke that is being drawn has a scene of its own, so keep a few.
    fn of(&mut self, scene: &Scene) -> &mut Found {
        let i = self.0.iter().position(|(s, _)| s.is_same(scene)).unwrap_or_else(|| {
            self.0.truncate(2);
            self.0.push((scene.clone(), Found::new()));
            self.0.len() - 1
        });
        self.0.swap(0, i);
        &mut self.0[0].1
    }
    pub fn forget(&mut self) {
        self.0.clear();
    }
}

/// A group placed as a block, and the layer it is on.
#[derive(Clone, Copy)]
struct Inside<'a> {
    group: &'a Id,
    layer: &'a Id,
    place: Place<'a>,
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
    pub problems: BTreeSet<Problem>,
}

/// Every row and node in timeline order, front to back.
fn timeline_order(scene: &Scene) -> BTreeMap<&Id, usize> {
    let mut order = BTreeMap::new();
    let mut stack = scene.groups.get_key_value(&Id::root()).map(|(id, _)| id).into_iter().collect::<Vec<_>>();
    while let Some(id) = stack.pop() {
        let next = order.len();
        if order.insert(id, next).is_some() {
            continue;
        }
        if let Some(group) = scene.groups.get(id) {
            stack.extend(group.rows.iter().chain(&group.nodes).rev().filter(|i| !order.contains_key(i)));
        } else if let Some(layer) = scene.layers.get(id) {
            // The parts of a drawing also have an order.
            let blocks = layer.blocks.iter().filter_map(|b| scene.blocks.get(b));
            stack.extend(blocks.map(|b| &b.places).filter(|i| !order.contains_key(i)));
        }
    }
    order
}

/// Where something comes among other inputs. Rows go by the timeline. A node
/// without a row takes the place of whatever feeds it, so adding an effect
/// doesn't move a layer behind the others. A group goes where the front thing
/// it shows is, which may not be its first row.
fn place_in_order<'a>(
    id: &'a Id,
    scene: &Scene,
    order: &BTreeMap<&Id, usize>,
    inputs: &BTreeMap<&'a Id, Vec<&'a Id>>,
    known: &mut BTreeMap<&'a Id, usize>,
) -> usize {
    if let Some(place) = known.get(id) {
        return *place;
    }
    let own = order.get(id).copied().unwrap_or(usize::MAX);
    // Also ends the search if there is a loop.
    known.insert(id, own);
    let group = scene.groups.get(id);
    let counts = |from: &&&Id| match group {
        Some(group) => group.rows.contains(**from) || group.nodes.contains(**from),
        None => scene.nodes.contains_key(id),
    };
    let feeding = inputs.get(id).into_iter().flatten().filter(counts);
    let place = feeding.map(|id| place_in_order(id, scene, order, inputs, known)).min().unwrap_or(own);
    known.insert(id, place);
    place
}

/// What feeds each thing, front to back as far as the order goes. Depth isn't
/// included, since it can depend on the frame.
pub fn inputs(scene: &Scene) -> BTreeMap<&Id, Vec<&Id>> {
    let order = timeline_order(scene);
    let mut inputs: BTreeMap<&Id, Vec<&Id>> = BTreeMap::new();
    for wire in scene.wires.values().filter(|w| w.is_image()) {
        inputs.entry(&wire.to).or_default().push(&wire.from);
    }
    let mut places = BTreeMap::new();
    for id in inputs.values().flatten().copied().collect::<Vec<_>>() {
        place_in_order(id, scene, &order, &inputs, &mut places);
    }
    for from in inputs.values_mut() {
        from.sort_by_key(|id| (places[id], order.get(id).copied(), *id));
    }
    inputs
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
}

impl<'a> Walker<'a> {
    pub fn new(scene: &'a Scene, tools: Tools<'a>) -> Walker<'a> {
        let Tools { registry, shapes, known, bypassed, tool, editing, colors } = tools;
        let mut values: BTreeMap<&Id, Vec<&Wire>> = BTreeMap::new();
        for wire in scene.wires.values().filter(|w| !w.is_image()) {
            values.entry(&wire.to).or_default().push(wire);
        }
        let mut walker = Walker {
            scene,
            registry,
            shapes,
            inputs: inputs(scene),
            values,
            colors,
            known: known.of(scene),
            asking: vec![],
            bypassed,
            tool,
            steps: 0,
            live: None,
            only: None,
            editing,
            problems: BTreeSet::new(),
        };
        walker.check_values();
        walker
    }

    /// Reports wires that can't carry anything.
    fn check_values(&mut self) {
        let scene = self.scene;
        // A layer stands for the nodes on it.
        let nodes = |id: &Id| -> Vec<&'a Node> {
            let blocks = scene.layers.get(id).into_iter().flat_map(|l| &l.blocks).filter_map(|b| scene.blocks.get(b));
            let placed = blocks.filter_map(|b| scene.nodes.get(&b.places));
            scene.nodes.get(id).into_iter().chain(placed).map(|n| &**n).collect()
        };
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
            let output = if wire.output == "image" { Some(ValueType::Image) } else { from.iter().find_map(|n| self.registry.output_type(n, &wire.output)) };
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
        sorted(self.output(root, frame, 0, None))
    }

    /// What something shows. `inside` is the group placed by a block that is
    /// being drawn, whose nodes follow that block's time and cels.
    fn output(&mut self, id: &'a Id, frame: i32, depth: u32, inside: Option<(&'a Id, Place<'a>)>) -> Vec<Item> {
        self.steps += 1;
        if depth > MAX_DEPTH || self.steps > MAX_STEPS {
            self.problems.insert(Problem::new(&self.scene.info.id, "the graph is too large or contains a loop"));
            return vec![];
        }
        let place = Place::plain(frame);
        if self.scene.groups.contains_key(id) {
            return if self.bypassed.contains(id) { vec![] } else { self.group(id, place, frame, depth) };
        }
        let Some((layer_id, layer)) = self.scene.layers.get_key_value(id) else {
            let inside = inside.filter(|(group, _)| self.scene.groups[*group].nodes.contains(id));
            let input = self.wired(id, frame, depth, inside);
            return self.node(id, inside.map_or(place, |i| i.1), input, depth);
        };

        let input = self.wired(id, frame, depth, None);
        let mut items = match self.scene.active_block(id, frame) {
            // Nothing is active: a source shows nothing, and a modifier has no effect.
            None => input,
            // A bypassed effect has no effect, and a bypassed drawing isn't shown.
            Some(active) if self.bypassed.contains(id) => {
                if self.scene.drawing_of(&active.block.places).is_some() { vec![] } else { input }
            }
            Some(active) => {
                let place = Place { block: Some(active.block), layer: Some(layer_id), local: active.local, frame };
                let places = &active.block.places;
                if self.scene.groups.contains_key(places) {
                    if !input.is_empty() {
                        self.problems.insert(Problem::new(active.block_id, "a group used as a block can't take an input yet"));
                    }
                    self.group(places, place, frame, depth)
                } else {
                    self.node(places, place, input, depth)
                }
            }
        };
        items.iter_mut().for_each(|i| i.z = i.z.saturating_add(layer.z));
        items
    }

    fn wired(&mut self, id: &Id, frame: i32, depth: u32, inside: Option<(&'a Id, Place<'a>)>) -> Vec<Item> {
        let from = self.inputs.get(id).cloned().unwrap_or_default();
        from.into_iter().flat_map(|id| self.output(id, frame, depth + 1, inside)).collect()
    }

    fn group(&mut self, id: &'a Id, place: Place<'a>, frame: i32, depth: u32) -> Vec<Item> {
        let group = &self.scene.groups[id];
        let inside = place.block.map(|_| (id, place));
        let mut items = self.wired(id, frame, depth, inside);
        items.iter_mut().for_each(|i| i.z = i.z.saturating_add(group.z));
        items
    }

    /// What is connected to a node's second picture, as one. It is empty if
    /// nothing is.
    fn matte(&mut self, id: &'a Id, place: Place<'a>, depth: u32) -> Expr {
        let wire = self.value_wires(id, place).find(|w| w.socket == MATTE && w.output == IMAGE);
        let Some(wire) = wire else { return Expr::Flat(vec![]) };
        let scene = self.scene;
        let group = place.block.and_then(|b| scene.groups.get_key_value(&b.places)).filter(|(_, g)| g.nodes.contains(&wire.from));
        // It counts in full, even where only some layers are drawn.
        let only = self.only.take();
        let items = self.output(&wire.from, place.frame, depth + 1, group.map(|(id, _)| (id, place)));
        self.only = only;
        flatten(items).map_or(Expr::Flat(vec![]), |i| i.expr)
    }

    fn node(&mut self, id: &'a Id, place: Place<'a>, input: Vec<Item>, depth: u32) -> Vec<Item> {
        let Some((kind, values, live)) = self.evaluate(id, place) else { return input };
        let matte = self.registry.types[kind].takes_matte().then(|| Box::new(self.matte(id, place, depth)));
        let with = |values, input| Expr::Node { kind, values, live: live.clone(), input, matte: matte.clone() };
        match self.registry.types[kind].node.role() {
            Role::Value => vec![],
            Role::Source => {
                let drawn = place.layer.filter(|_| self.scene.nodes[id].drawing.is_some());
                if self.only.is_some_and(|only| drawn.is_none_or(|l| !only.contains(l))) {
                    return vec![];
                }
                vec![Item { z: 0, layer: place.layer.cloned(), expr: with(values, None) }]
            }
            Role::PerLayer => {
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
        if self.editing.is_none() && self.registry.types[kind].node.editor_only() {
            return None;
        }
        let cel = self.cel(node, place);
        let shapes = cel.map(|(id, cel)| self.shapes.of(id, cel)).unwrap_or_default();
        let registered = &self.registry.types[kind];
        let values = self.eval(id, place, View::default(), &shapes, |node, eval| node.evaluate(eval))?;
        if !values.iter().map(GpuValue::kind).eq(registered.node.params().iter().map(|p| p.1)) {
            self.problems.insert(Problem::new(id, format!("{} returned the wrong values", node.kind)));
            return None;
        }
        let live = match (&self.live, cel) {
            (Some(live), Some((id, _))) if live.cel == *id => Some(live.shapes.clone()),
            _ => None,
        };
        let shown = |v: &GpuValue| matches!(v, GpuValue::Shapes(set) if !set.shapes().is_empty());
        let live = live.and_then(|shapes| self.eval(id, place, View::default(), &shapes, |node, eval| node.evaluate(eval)));
        Some((kind, values, live.filter(|values| values.iter().any(shown))))
    }

    /// The cel that a stroke or fill node shows.
    fn cel(&self, node: &Node, place: Place<'a>) -> Option<(&'a Id, &'a Arc<studio_model::Cel>)> {
        let (_, block) = node.drawing.as_ref().zip(place.block)?;
        self.scene.cels.get_key_value(self.scene.cel_of(block, place.local, place.frame)?)
    }

    /// Lets a node look at its values and inputs.
    pub fn eval<R>(&mut self, id: &'a Id, place: Place<'a>, view: View, shapes: &CelShapes, f: impl FnOnce(&dyn NodeType, &Eval) -> R) -> Option<R> {
        let node = self.scene.nodes.get(id)?;
        let kind = self.registry.get(&node.kind, node.kind_version)?;
        let picked = kind.settings().iter().filter(|s| matches!(s.input, Input::Peg { .. }) && node.params.iter().any(|p| p.0 == s.name));
        let wired: Vec<&str> = self.value_wires(id, place).map(|w| &*w.socket).chain(picked.map(|s| s.name)).collect();
        let tool = view.tool.or(self.tool.filter(|t| t.0 == *id).map(|t| &*t.1));
        // Only tools need these.
        let pegs = tool.zip(place.layer).map_or(vec![], |(_, layer)| cmd::pegs_on(self.scene, layer));
        let (cel, colors, editing, scene) = (self.cel(node, place).map(|c| c.1), self.colors, self.editing, self.scene);
        let walker = RefCell::new(self);
        let ask = |name: &str, frame: i32| walker.borrow_mut().input(id, place, name, frame);
        let eval = Eval {
            params: &node.params,
            time: place.local as f32,
            frame: place.frame,
            unit: view.unit,
            scale: view.scale,
            pixel: view.pixel,
            tool,
            pointer: view.pointer,
            shapes,
            keys: &node.keys,
            looped: place.block.and_then(Block::repeats),
            cel,
            tool_values: view.tool_values,
            colors: Some(colors),
            wired: &wired,
            ask: Some(&ask),
            pegs: &pegs,
            view: editing,
            scene: Some(scene),
        };
        Some(f(kind, &eval))
    }

    /// The wires with values for a node. For an effect on the timeline they end
    /// at its layer.
    fn value_wires(&self, id: &'a Id, place: Place<'a>) -> impl Iterator<Item = &'a Wire> + use<'a> {
        let layer = place.layer.filter(|_| place.block.is_some_and(|b| b.places == *id));
        let find = |id: &Id| self.values.get(id).cloned().unwrap_or_default();
        find(id).into_iter().chain(layer.map(find).into_iter().flatten())
    }

    /// What an input has on a frame.
    fn input(&mut self, id: &'a Id, place: Place<'a>, name: &str, frame: i32) -> Option<Data> {
        let key = (id.clone(), place.layer.cloned(), name.to_string(), frame);
        if let Some(found) = self.known.get(&key) {
            return found.clone();
        }
        if self.asking.contains(&key) || self.asking.len() > MAX_DEPTH as usize {
            self.problems.insert(Problem::new(id, format!("\"{name}\" depends on itself")));
            return None;
        }
        self.asking.push(key.clone());
        let found = self.find_input(id, place, name, frame).filter(Data::is_valid);
        self.asking.pop();
        // Colors can change without the scene changing.
        if !matches!(found, Some(Data::Color(_))) {
            self.known.insert(key, found.clone());
        }
        found
    }

    fn find_input(&mut self, id: &'a Id, place: Place<'a>, name: &str, frame: i32) -> Option<Data> {
        let scene = self.scene;
        let node = scene.nodes.get(id)?;
        let kind = self.registry.get(&node.kind, node.kind_version)?;
        let place = match place.layer {
            None => Place::plain(frame),
            Some(layer) => {
                let active = scene.active_block(layer, frame)?;
                Place { block: Some(active.block), layer: Some(layer), local: active.local, frame }
            }
        };
        let wire = |name: &str| self.value_wires(id, place).find(|w| w.socket == name);
        if let Some(wire) = wire(name) {
            let wanted = self.registry.input_type(node, name).filter(|k| *k != ValueType::Image)?;
            return self.value(&wire.from, &wire.output, place)?.to(wanted);
        }
        let Input::Peg { seen_from } = kind.settings().iter().find(|s| s.name == name)?.input else { return None };
        let (layer, peg) = cmd::read_peg_reference(&node.params.iter().find(|(key, _)| key == name)?.1)?;
        let until = wire(seen_from).map(|w| &w.from);
        let found = self.peg(id, place, &layer, &peg, until, frame);
        match found {
            Ok(peg) => peg.map(Data::Peg),
            Err(e) => {
                self.problems.insert(Problem::new(id, e));
                None
            }
        }
    }

    /// The value of a node's output.
    fn value(&mut self, from: &'a Id, output: &str, place: Place<'a>) -> Option<Data> {
        let scene = self.scene;
        let beside = place.block.and_then(|b| scene.groups.get(&b.places)).is_some_and(|g| g.nodes.contains(from));
        let (id, place) = if let Some((layer, _)) = scene.layers.get_key_value(from) {
            let active = scene.active_block(layer, place.frame)?;
            (&active.block.places, Place { block: Some(active.block), layer: Some(layer), local: active.local, frame: place.frame })
        } else if beside {
            (from, place)
        } else {
            (from, Place::plain(place.frame))
        };
        self.eval(id, place, View::default(), CelShapes::none(), |node, eval| node.output(eval, output))?
    }

    /// Where a layer's peg shows on a frame: in the output of `until`, or else
    /// in the picture. That goes as far as the nodes that depend on the peg
    /// themselves, so that something can move a drawing by its own peg.
    fn peg(&mut self, user: &'a Id, place: Place<'a>, layer: &Id, name: &str, until: Option<&'a Id>, frame: i32) -> Result<Option<PegValue>, String> {
        let scene = self.scene;
        let missing = || format!("there is no peg called \"{name}\"");
        let (layer, _) = scene.layers.get_key_value(layer).ok_or_else(missing)?;
        let Some(active) = scene.active_block(layer, frame) else { return Ok(None) };
        // A drawing without the peg keeps it where it was on the one before.
        let cels: Vec<&Id> = match scene.timed_by(&active.block.places) {
            Some((_, by)) => {
                let until = by.timings().iter().rev().filter_map(studio_model::timing).filter(|(from, _)| *from <= frame);
                until.filter_map(|(_, name)| scene.cel_named(&active.block.places, name)).collect()
            }
            None => active.block.cels.iter().rev().filter(|(start, _)| *start <= active.local).map(|c| &c.1).collect(),
        };
        let mut pegs = cels.into_iter().filter_map(|cel| scene.cels.get(cel)?.art.as_ref()?.pegs.iter().find(|p| p.name == *name));
        let Some(at) = pegs.next().map(|p| p.at) else {
            return if cmd::pegs_on(scene, layer).iter().any(|p| p == name) { Ok(None) } else { Err(missing()) };
        };
        let group = &active.block.places;
        let node = scene.groups.get(group).and_then(|g| g.nodes.iter().find(|n| scene.nodes.get(n).is_some_and(|n| n.drawing.is_some())));
        let Some(node) = node else { return Ok(None) };
        let here = Place { block: Some(active.block), layer: Some(layer), local: active.local, frame };

        let mut avoid: BTreeSet<&Id> = [user].into();
        avoid.extend(place.layer.filter(|_| place.block.is_some_and(|b| b.places == *user)));
        let mut stack: Vec<&Id> = avoid.iter().copied().collect();
        while let Some(id) = stack.pop() {
            let next = self.values.values().flatten().filter(|w| w.from == *id).map(|w| &w.to);
            stack.extend(next.filter(|to| avoid.insert(to)).collect::<Vec<_>>());
        }
        let mut steps = vec![];
        let stop = Stop { until, avoid };
        self.climb(node, Some(Inside { group, layer, place: here }), frame, 0, &stop, &mut steps)
            .map_err(|_| if until.is_some() { format!("\"{name}\" isn't in what is connected here") } else { format!("the drawing with \"{name}\" isn't in the picture") })?;
        let registry = self.registry;
        let map = |p: [f32; 2]| {
            steps.iter().try_fold(p, |p, step: &Step| match registry.types[step.kind].node.to_output(&step.values, p) {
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

    /// The nodes between a layer's drawing and the scene's output, starting at
    /// the drawing. For an effect, they start after it, and for a node inside
    /// the drawing, after that. Takes the first route that works if there are several.
    pub fn route(&mut self, layer: &Id, inside: Option<&Id>, frame: i32) -> Result<Vec<Step>, String> {
        let known = self.scene.layers.get_key_value(layer).map(|(id, _)| id);
        let Some(layer) = known.or(self.scene.nodes.get_key_value(layer).map(|(id, _)| id)) else {
            return Err("this layer does not exist".into());
        };
        if self.bypassed.contains(layer) {
            return Err("this layer is bypassed".into());
        }
        let mut steps = vec![];
        let block = self.scene.active_block(layer, frame);
        let placed = block.and_then(|active| {
            let group = self.scene.groups.get(&active.block.places)?;
            let node = group.nodes.iter().find(|id| match inside {
                Some(node) => node == *id,
                None => self.scene.nodes.get(id).is_some_and(|n| n.drawing.is_some()),
            })?;
            let place = Place { block: Some(active.block), layer: Some(layer), local: active.local, frame };
            Some((node, Inside { group: &active.block.places, layer, place }))
        });
        if inside.is_some() && placed.is_none() {
            return Err("this node isn't used on this frame".into());
        }
        let (from, inside) = placed.map_or((layer, None), |(node, inside)| (node, Some(inside)));
        self.climb(from, inside, frame, 0, &Stop::default(), &mut steps)?;
        Ok(steps)
    }

    fn climb(
        &mut self,
        id: &'a Id,
        inside: Option<Inside<'a>>,
        frame: i32,
        depth: u32,
        stop: &Stop,
        steps: &mut Vec<Step>,
    ) -> Result<(), String> {
        self.steps += 1;
        if stop.until == Some(id) || stop.until.is_none() && *id == Id::root() {
            return Ok(());
        }
        if depth > MAX_DEPTH || self.steps > MAX_STEPS {
            return Err("the graph is too large or contains a loop".into());
        }
        let scene = self.scene;
        // Something can also be seen by what it cuts out of something else.
        let (images, mattes): (Vec<&Wire>, Vec<&Wire>) = scene.wires.values().map(|w| &**w).filter(|w| w.from == *id && w.is_picture()).partition(|w| w.is_image());
        let mut failure = "this layer isn't connected to the picture".to_string();
        for (to, through) in images.into_iter().map(|w| (&w.to, true)).chain(mattes.into_iter().map(|w| (&w.to, false))) {
            if stop.avoid.contains(to) && stop.until.is_none() {
                return Ok(());
            }
            let before = steps.len();
            let mut next = (to, inside);
            let mut node = None;
            if let Some(out) = inside.filter(|i| i.group == to) {
                next = (out.layer, None);
            } else if scene.nodes.contains_key(to) {
                node = Some((to, inside.map_or(Place::plain(frame), |i| i.place)));
            } else if let Some((layer, active)) = scene.layers.get_key_value(to).and_then(|(l, _)| Some((l, scene.active_block(l, frame)?))) {
                if scene.groups.contains_key(&active.block.places) {
                    failure = "a group used as a block can't take an input yet".into();
                    continue;
                }
                if !self.bypassed.contains(to) {
                    node = Some((&active.block.places, Place { block: Some(active.block), layer: Some(layer), local: active.local, frame }));
                }
            }
            if let Some((node, place)) = node.filter(|_| through)
                && let Some((kind, values, _)) = self.evaluate(node, place)
            {
                steps.push(Step { kind, values });
            }
            match self.climb(next.0, next.1, frame, depth + 1, stop, steps) {
                Ok(()) => return Ok(()),
                Err(e) => failure = e,
            }
            steps.truncate(before);
        }
        Err(failure)
    }
}

/// Where to stop on the way to the picture.
#[derive(Default)]
struct Stop<'a> {
    until: Option<&'a Id>,
    avoid: BTreeSet<&'a Id>,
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
