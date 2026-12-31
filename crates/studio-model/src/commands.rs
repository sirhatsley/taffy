//! Transactions behind common animator actions. Each function reads a scene and
//! returns a change to pass to [`Editor::apply`](crate::Editor::apply).

use crate::edit::{Edit, Transaction};
use crate::record::*;
use crate::scene::Scene;
use crate::{Id, Tag, ValueType};
use std::collections::BTreeMap;
use std::fmt;

mod cels;
mod colors;
mod functions;
mod graph;
mod media;
mod parts;
mod place;
mod presets;
mod sound;
mod timeline;
pub use cels::*;
pub use colors::*;
pub use functions::*;
pub use graph::*;
pub use media::*;
pub use parts::*;
pub use place::*;
pub use sound::*;
pub use presets::*;
pub use timeline::*;

use std::sync::Arc;

/// Why an action can't be done. The text is suitable for showing to the user.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    NoBlock,
    NotADrawing,
    MissingArt,
    CelExists,
    NotFound(Id),
    TooShort,
    NotHere,
    AlreadyConnected,
    /// A block is in the way.
    Overlap,
    /// Drawings and effects on one layer.
    Mixed,
    /// A peg's name is taken, or empty.
    BadPegName,
    /// The same for a drawing.
    BadName,
    NoPreset,
    /// A preset with layers, inside of a drawing.
    HasLayers,
    Loop,
    /// Another node picks the drawing for this frame, and the one with this name
    /// doesn't exist yet.
    NotDrawn(String),
    /// Another node picks the drawings, so they can't be placed by hand.
    Timed,
    /// The type of a node isn't installed, so nobody knows what fits.
    NotInstalled(String),
    /// An output that doesn't fit an input.
    WrongType { gives: ValueType, takes: ValueType },
    /// Something was drawn with a node that should follow another one.
    OwnDrawings,
    /// An animated setting, on a frame where its node isn't active.
    NotActive,
    /// A formula decides a setting on this frame.
    Expression,
    /// Two groups have a color with the same ID.
    SameColor,
    /// Several drawings for something without a block to say when each one shows.
    NotPlaced,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::NoBlock => write!(f, "There is no drawing on this frame. Press N to start one"),
            Refused::NotADrawing => write!(f, "This block is not a drawing"),
            Refused::MissingArt => write!(f, "This drawing's file is missing or unreadable"),
            Refused::NotDrawn(name) => write!(f, "The drawing \"{name}\" doesn't exist yet. Press N to make it"),
            Refused::Timed => write!(f, "Something in the graph picks the drawings here. Disconnect its Timing to place them by hand"),
            Refused::NotInstalled(kind) => write!(f, "\"{kind}\" isn't installed, so nothing new can be connected to it"),
            Refused::WrongType { gives, takes } => write!(f, "This is for a {}, and that is a {}", takes.label(), gives.label()),
            Refused::OwnDrawings => write!(f, "This node has drawings of its own, so it can't follow another one. Add a new node for that"),
            Refused::CelExists => write!(f, "This frame already starts a new drawing"),
            Refused::NotFound(id) => write!(f, "{id} does not exist"),
            Refused::NotHere => write!(f, "This can't be done here"),
            Refused::AlreadyConnected => write!(f, "These are already connected"),
            Refused::Overlap => write!(f, "There is already something on these frames"),
            Refused::Mixed => write!(f, "A layer holds either drawings or effects, not both"),
            Refused::NotActive => write!(f, "This setting is animated, and its effect isn't on this frame"),
            Refused::Expression => write!(f, "An expression sets this value here. Change it in the Function Editor, or make its keyframe another type"),
            Refused::BadPegName => write!(f, "A peg needs a name that no other peg on its drawing has"),
            Refused::BadName => write!(f, "A drawing needs a name that no other one beside it has"),
            Refused::SameColor => write!(f, "That group already has a color with this ID"),
            Refused::Loop => write!(f, "That would make a loop"),
            Refused::HasLayers => write!(f, "This preset has layers, which need a place on the timeline. Add it outside of the drawing"),
            Refused::NoPreset => write!(f, "This can't be used as a preset"),
            Refused::NotPlaced => write!(f, "Put this on the timeline first, with Place node (Shift+P). Without that, it has one drawing for every frame"),
            Refused::TooShort => write!(f, "A block must be at least one frame long"),
        }
    }
}
impl std::error::Error for Refused {}

type Result<T> = std::result::Result<T, Refused>;

/// The type of the node that puts several images on top of each other.
pub const COMPOSITE: &str = "core.composite";

/// Edits a working copy of the scene and collects the changes.
struct Builder {
    scene: Scene,
    edits: Vec<Edit>,
}

impl Builder {
    fn new(scene: &Scene) -> Builder {
        Builder { scene: scene.clone(), edits: vec![] }
    }
    fn push(&mut self, edit: Edit) {
        self.scene.apply(edit.clone());
        self.edits.push(edit);
    }
    fn done(mut self, label: &str) -> Transaction {
        self.send_pegs();
        Transaction::new(label, self.edits)
    }

    fn wire(&mut self, from: &Id, to: &Id, socket: &str, automatic: bool) {
        self.wire_output(from, IMAGE, to, socket, automatic);
    }

    fn wire_output(&mut self, from: &Id, output: &str, to: &Id, socket: &str, automatic: bool) {
        let wire = Wire { from: from.clone(), to: to.clone(), output: output.into(), socket: socket.into(), automatic, extra: vec![] };
        self.push(Edit::Wire(Id::new("w"), Some(Arc::new(wire))));
    }

    /// Adds a row at the front of a group. Another group is wired to the group's
    /// composite. What goes on a layer gets wires of its own.
    fn add_row(&mut self, parent: &Id, row: &Id) -> Result<()> {
        let mut group = get(&self.scene.groups, parent)?;
        group.rows.insert(0, row.clone());
        self.push(Edit::Group(parent.clone(), Some(Arc::new(group))));
        let composite = match self.composite(parent) {
            Some(id) => id,
            None => self.add_composite(parent, false)?,
        };
        if self.scene.groups.contains_key(row) {
            self.wire(row, &composite, IMAGE, true);
        }
        Ok(())
    }

    /// Adds a drawing block one frame long. Returns the block.
    fn add_drawing(&mut self, layer_id: &Id, frame: i32) -> Result<Id> {
        let mut layer = get(&self.scene.layers, layer_id)?;
        if let Some(kind) = &layer.node {
            // Set up like the one before it.
            let like = self.scene.placed_on(layer_id).into_iter().rev().filter_map(|n| self.scene.nodes.get(n)).find(|n| n.kind == *kind);
            let node = like.map_or(Node::new(kind), |n| Node { position: None, ..Node::clone(n) });
            return Ok(self.add_single(layer_id, node, frame)?.0);
        }
        let name = next_name(&layer.name, self.scene.groups.values().map(|g| g.name.as_str()));

        let preset = drawing_preset(&self.scene, layer.preset.as_ref());
        let group_id = self.use_preset(&preset, &name, frame)?;
        self.own_parts(&group_id, &layer)?;
        self.tag_like(&group_id, layer_id)?;

        let block_id = Id::new("b");
        self.push(Edit::Block(block_id.clone(), Some(Arc::new(Block::new(group_id.clone(), frame, 1)))));
        layer.blocks.push(block_id.clone());
        self.push(Edit::Layer(layer_id.clone(), Some(Arc::new(layer))));
        self.wire_new(&group_id, layer_id, frame)?;
        self.add_cel(&block_id, 0)?;
        Ok(block_id)
    }

    /// Tags a new drawing and its nodes like the ones on the layer.
    fn tag_like(&mut self, group: &Id, layer: &Id) -> Result<()> {
        let scene = self.scene.clone();
        let Some(like) = scene.placed_on(layer).into_iter().last().filter(|p| scene.groups.contains_key(*p)) else { return Ok(()) };
        let tags: BTreeMap<String, Tag> = scene.nodes_in(like).into_iter().filter_map(|n| scene.nodes.get(n)).filter_map(|n| Some((n.part(), n.tag?))).collect();
        for id in scene.nodes_in(group) {
            let tag = tags.get(&scene.nodes[id].part()).copied();
            if tag != scene.nodes[id].tag {
                self.edit_node(id, |n| n.tag = tag)?;
            }
        }
        match scene.groups[like].tag {
            Some(tag) => self.edit_group(group, |g| g.tag = Some(tag)),
            None => Ok(()),
        }
    }

    /// Starts an empty cel at a frame within a block. Returns the cel.
    fn add_cel(&mut self, block_id: &Id, local: i32) -> Result<Id> {
        if self.scene.blocks.get(block_id).is_some_and(|b| self.scene.timed_by(&b.places).is_some()) {
            return Err(Refused::Timed);
        }
        let mut block = get(&self.scene.blocks, block_id)?;
        let at = match block.cels.binary_search_by_key(&local, |(frame, _)| *frame) {
            Ok(_) => return Err(Refused::CelExists),
            Err(at) => at,
        };
        let drawing_id = self.scene.drawing_of(&block.places).ok_or(Refused::NotADrawing)?.clone();
        let mut drawing = get(&self.scene.drawings, &drawing_id)?;
        let layer = self.scene.layer_of(&block.places).map_or("cel", |l| &self.scene.layers[l].name);
        let base = self.scene.groups.get(&block.places).map_or(layer, |g| &g.name);
        let used = drawing.cels.iter().filter_map(|c| self.scene.cels.get(c)).map(|c| c.name.as_str());
        let cel = Cel::new(&next_name(base, used));
        let cel_id = Id::new("c");
        self.push(Edit::Cel(cel_id.clone(), Some(Arc::new(cel))));
        drawing.cels.push(cel_id.clone());
        self.push(Edit::Drawing(drawing_id, Some(Arc::new(drawing))));
        block.cels.insert(at, (local, cel_id.clone()));
        self.push(Edit::Block(block_id.clone(), Some(Arc::new(block))));
        Ok(cel_id)
    }

    fn cel_for_stroke(&mut self, layer_id: &Id, frame: i32, auto_create: bool) -> Result<Id> {
        let scene = self.scene.clone();
        // A layer of modifiers can't also hold drawings.
        let layer = get(&scene.layers, layer_id)?;
        let mut blocks = layer.blocks.iter().filter_map(|b| scene.blocks.get(b));
        if blocks.any(|b| scene.drawing_of(&b.places).is_none()) {
            return Err(Refused::NotADrawing);
        }
        let Some(active) = scene.active_block(layer_id, frame) else {
            if !auto_create {
                return Err(Refused::NoBlock);
            }
            let block = self.add_drawing(layer_id, frame)?;
            return Ok(self.scene.blocks[&block].cels[0].1.clone());
        };
        if scene.timed_by(&active.block.places).is_some() {
            return self.timed_cel(active.block, frame, auto_create);
        }
        match active.block.cel_at(active.local) {
            Some((start, cel)) if !auto_create || start == active.local => Ok(cel.clone()),
            None if !auto_create => Err(Refused::NotADrawing),
            _ => self.add_cel(active.block_id, active.local),
        }
    }

    /// The cel that another node asks for on a frame. With `create`, one that
    /// doesn't exist yet is added to the drawing.
    fn timed_cel(&mut self, block: &Block, frame: i32, create: bool) -> Result<Id> {
        let scene = self.scene.clone();
        let name = scene.timed_by(&block.places).and_then(|(_, n)| n.timing(frame)).ok_or(Refused::NotHere)?;
        if let Some(cel) = scene.cel_named(&block.places, name) {
            return Ok(cel.clone());
        }
        if !create {
            return Err(Refused::NotDrawn(name.into()));
        }
        let drawing_id = scene.drawing_of(&block.places).ok_or(Refused::NotADrawing)?;
        let mut drawing = get(&scene.drawings, drawing_id)?;
        let cel = Id::new("c");
        self.push(Edit::Cel(cel.clone(), Some(Arc::new(Cel::new(name)))));
        drawing.cels.push(cel.clone());
        self.push(Edit::Drawing(drawing_id.clone(), Some(Arc::new(drawing))));
        Ok(cel)
    }

    fn change_art(&mut self, cel_id: &Id, change: impl FnOnce(&mut Art)) -> Result<()> {
        let mut cel = get(&self.scene.cels, cel_id)?;
        change(cel.art.as_mut().ok_or(Refused::MissingArt)?);
        self.push(Edit::Cel(cel_id.clone(), Some(Arc::new(cel))));
        Ok(())
    }

    /// Gives something its automatic wire back if it has no output. That goes to
    /// its group's composite. An effect without an input has nothing to show.
    fn restore_automatic(&mut self, from: &Id) {
        let effect = self.scene.nodes.get(from).is_some_and(|n| !n.draws());
        let idle = effect && self.scene.layer_of(from).is_none() && !self.scene.wires.values().any(|w| w.is_image() && w.to == *from);
        if idle || self.scene.wires.values().any(|w| w.is_picture() && w.from == *from) {
            return;
        }
        let composite = parent(&self.scene, from).and_then(|p| self.composite(&p));
        if let Some(composite) = composite.filter(|c| !feeds(&self.scene, c, from)) {
            self.wire(from, &composite, IMAGE, true);
        }
    }
}

fn get<T: Clone>(table: &crate::scene::Table<T>, id: &Id) -> Result<T> {
    table.get(id).map(|r| T::clone(r)).ok_or_else(|| Refused::NotFound(id.clone()))
}

/// `legs` becomes `legs-1`, or one more than the highest number in use.
fn next_name<'a>(base: &str, used: impl Iterator<Item = &'a str>) -> String {
    let highest = used
        .filter_map(|name| name.strip_prefix(base)?.strip_prefix('-')?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("{base}-{}", highest.saturating_add(1))
}

pub fn add_group(scene: &Scene, parent: &Id, name: &str) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let id = Id::new("g");
    b.push(Edit::Group(id.clone(), Some(Arc::new(Group::new(name)))));
    b.add_composite(&id, false)?;
    b.add_row(parent, &id)?;
    Ok((b.done("Add group"), id))
}

pub fn add_layer(scene: &Scene, parent: &Id, name: &str) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let id = Id::new("l");
    b.push(Edit::Layer(id.clone(), Some(Arc::new(Layer::new(name)))));
    b.add_row(parent, &id)?;
    Ok((b.done("Add layer"), id))
}

/// A new layer with a one-frame drawing on it, as one step. Returns the layer.
pub fn add_drawing_layer(scene: &Scene, parent: &Id, name: &str, frame: i32) -> Result<(Transaction, Id)> {
    add_preset_layer(scene, parent, name, frame, None)
}

/// The same with drawings made from a preset.
pub fn add_preset_layer(scene: &Scene, parent: &Id, name: &str, frame: i32, preset: Option<&Id>) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let id = Id::new("l");
    let layer = Layer { preset: preset.cloned(), ..Layer::new(name) };
    b.push(Edit::Layer(id.clone(), Some(Arc::new(layer))));
    b.add_row(parent, &id)?;
    b.add_drawing(&id, frame)?;
    Ok((b.done("Add layer"), id))
}

/// "Add new drawing": a one-frame block holding a Brush node, a Fill node and other parts.
pub fn add_drawing(scene: &Scene, layer: &Id, frame: i32) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let block = b.add_drawing(layer, frame)?;
    Ok((b.done("Add drawing"), block))
}

/// Adds a block holding a single node, such as a transform.
pub fn add_node(scene: &Scene, layer_id: &Id, node: Node, start: i32, length: i32) -> Result<(Transaction, Id)> {
    if length < 1 {
        return Err(Refused::TooShort);
    }
    let mut b = Builder::new(scene);
    let mut layer = get(&scene.layers, layer_id)?;
    let node_id = Id::new("n");
    b.push(Edit::Node(node_id.clone(), Some(Arc::new(node))));
    let block_id = Id::new("b");
    b.push(Edit::Block(block_id.clone(), Some(Arc::new(Block::new(node_id.clone(), start, length)))));
    layer.blocks.push(block_id.clone());
    b.push(Edit::Layer(layer_id.clone(), Some(Arc::new(layer))));
    b.wire_new(&node_id, layer_id, start)?;
    Ok((b.done("Add node"), block_id))
}

/// Moves a row (a layer or group) in front of or behind others, whatever its position.
pub fn set_depth(scene: &Scene, row: &Id, z: i32) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    if let Ok(mut layer) = get(&scene.layers, row) {
        layer.z = z;
        b.push(Edit::Layer(row.clone(), Some(Arc::new(layer))));
    } else {
        let mut group = get(&scene.groups, row)?;
        group.z = z;
        b.push(Edit::Group(row.clone(), Some(Arc::new(group))));
    }
    Ok(b.done("Change depth"))
}

/// Drags the end of a block. A looping block repeats; any other holds its last
/// cel. Shortening drops cels from this block's list, but never deletes them.
pub fn resize_block(scene: &Scene, block_id: &Id, length: i32) -> Result<Transaction> {
    if length < 1 {
        return Err(Refused::TooShort);
    }
    let mut b = Builder::new(scene);
    let mut block = get(&scene.blocks, block_id)?;
    let end = block.start.saturating_add(length);
    let layer = scene.layers.values().find(|l| l.blocks.contains(block_id));
    let mut others = layer.into_iter().flat_map(|l| &l.blocks).filter(|b| *b != block_id).filter_map(|b| scene.blocks.get(b));
    if others.any(|o| o.start >= block.end() && o.start < end) {
        return Err(Refused::Overlap);
    }
    block.visible_length = length;
    if !block.looping {
        block.content_length = length;
        block.cels.retain(|(frame, _)| *frame < length);
    }
    b.push(Edit::Block(block_id.clone(), Some(Arc::new(block))));
    Ok(b.done("Resize block"))
}

/// Turning looping off keeps the visible length and holds the last cel.
pub fn set_looping(scene: &Scene, block_id: &Id, looping: bool) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let mut block = get(&scene.blocks, block_id)?;
    block.looping = looping;
    b.push(Edit::Block(block_id.clone(), Some(Arc::new(block))));
    Ok(b.done(if looping { "Loop block" } else { "Stop looping block" }))
}

/// "New cel": starts an empty cel at this frame.
pub fn new_cel(scene: &Scene, layer: &Id, frame: i32) -> Result<(Transaction, Id)> {
    let active = scene.active_block(layer, frame).ok_or(Refused::NoBlock)?;
    let mut b = Builder::new(scene);
    let cel = b.add_cel(active.block_id, active.local)?;
    Ok((b.done("New cel"), cel))
}

/// Draws a stroke. Normally this edits the cel held on the frame. With
/// `auto_create`, a held frame gets a new cel and an empty layer a new block.
pub fn draw_stroke(scene: &Scene, layer: &Id, frame: i32, stroke: Stroke, auto_create: bool) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let cel = b.cel_for_stroke(layer, frame, auto_create)?;
    b.change_art(&cel, |art| art.strokes.push(stroke))?;
    Ok(b.done("Draw stroke"))
}

/// Makes the cel that `draw_stroke` would draw on, if it doesn't exist yet.
/// Used to show a stroke while it is being drawn.
pub fn cel_for_stroke(scene: &Scene, layer: &Id, frame: i32, auto_create: bool) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let cel = b.cel_for_stroke(layer, frame, auto_create)?;
    if b.scene.cels[&cel].art.is_none() {
        return Err(Refused::MissingArt);
    }
    Ok((b.done("New cel"), cel))
}

/// Replaces a cel's strokes with what an eraser left of them.
pub fn erase(scene: &Scene, cel: &Id, left: Vec<Stroke>) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    b.change_art(cel, |art| art.strokes = left)?;
    Ok(b.done("Erase"))
}

/// Changes the art of a cel.
pub fn edit_art(scene: &Scene, cel: &Id, label: &str, change: impl FnOnce(&mut Art)) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    b.change_art(cel, change)?;
    Ok(b.done(label))
}

/// Replaces the art of a node in a cel, given its [`Node::own`].
pub fn draw(scene: &Scene, cel: &Id, own: Option<&str>, label: &str, art: Art) -> Result<Transaction> {
    edit_art(scene, cel, label, |a| a.set_own(own, art))
}

/// Adds a fill. Filling always edits the cel already on the frame.
pub fn add_fill(scene: &Scene, layer: &Id, frame: i32, fill: Fill) -> Result<Transaction> {
    let active = scene.active_block(layer, frame).ok_or(Refused::NoBlock)?;
    let cel = scene.cel_of(active.block, active.local, frame).ok_or(Refused::NotADrawing)?;
    let mut b = Builder::new(scene);
    b.change_art(cel, |art| art.fills.push(fill))?;
    Ok(b.done("Fill"))
}

/// Copies a block. The copy uses the same nodes and cels, with its own timing. On
/// another layer it gets nodes of its own.
pub fn copy_block(scene: &Scene, block_id: &Id, to_layer: &Id, start: i32) -> Result<(Transaction, Id)> {
    let mut b = Builder::new(scene);
    let mut block = get(&scene.blocks, block_id)?;
    block.start = start;
    let id = Id::new("b");
    b.attach(&id, block, to_layer)?;
    Ok((b.done("Copy block"), id))
}

/// Removes a block. Its nodes and cels stay, since other blocks may use them.
pub fn remove_block(scene: &Scene, block_id: &Id) -> Result<Transaction> {
    remove_blocks(scene, std::slice::from_ref(block_id))
}

/// Whether an output fits an input, according to the types of the nodes. A type that
/// isn't installed keeps the wires it has, but gets no new ones.
pub fn check_wire(scene: &Scene, from: &Id, output: &str, to: &Id, socket: &str) -> Result<()> {
    if scene.catalog.is_empty() {
        return Ok(());
    }
    let info = |node: &Node| scene.catalog.of(node).ok_or_else(|| Refused::NotInstalled(node.kind.clone()));
    let gives = match scene.nodes.get(from) {
        Some(node) => info(node)?.output(output),
        // What a group shows, and the pegs and the timing of a drawing.
        None => [(IMAGE, ValueType::Image), (PEGS, ValueType::Pegs), (TIMING, ValueType::Timing)].into_iter().find(|o| o.0 == output).map(|o| o.1),
    };
    let takes = match scene.nodes.get(to) {
        Some(node) if socket == IMAGE => info(node).map(|_| Some(ValueType::Image))?,
        Some(node) => info(node)?.input(socket),
        None => (socket == IMAGE).then_some(ValueType::Image),
    };
    let (gives, takes) = gives.zip(takes).ok_or(Refused::NotHere)?;
    if takes.accepts(gives) { Ok(()) } else { Err(Refused::WrongType { gives, takes }) }
}

/// Whether something is only in the graph, and a block could place it.
pub fn is_free(scene: &Scene, id: &Id) -> bool {
    scene.layer_of(id).is_none() && scene.group_of(id).is_some_and(|home| scene.groups[home].nodes.contains(id) && holds_rows(scene, home))
}

/// Whether something has drawings whose timing it can give.
pub fn gives_timing(scene: &Scene, id: &Id) -> bool {
    ends(scene, id).iter().any(|places| match scene.nodes.get(places) {
        Some(node) => node.drawing.is_some() && scene.gives_timing(&node.kind),
        None => (scene.layer_of(places).is_some() || is_free(scene, places)) && scene.drawing_of(places).is_some(),
    })
}

/// Hands a value from one thing to an input or a setting of another. The picture
/// that `from` makes goes where it went before. With pegs, `from` can be a drawing
/// as well, and `to` uses the first of them until another one is chosen. A drawing can
/// also give its timing. That stands for every drawing on its layer.
pub fn connect_value(scene: &Scene, from: &Id, output: &str, to: &Id, socket: &str) -> Result<Transaction> {
    let (mut sources, targets) = (ends(scene, from), ends(scene, to));
    if output == TIMING && scene.groups.contains_key(from) {
        if !gives_timing(scene, from) {
            return Err(Refused::NotADrawing);
        }
        if let Some(layer) = scene.layer_of(from) {
            sources = ends(scene, layer);
        }
        // Something that draws needs the node with the drawings.
        if targets.iter().any(|to| scene.nodes.get(to).is_some_and(|n| n.draws())) {
            let brush = |g: &Id| scene.nodes_in(g).into_iter().find(|n| scene.nodes.get(n).is_some_and(|n| n.drawing.is_some() && scene.gives_timing(&n.kind))).cloned();
            sources = sources.iter().filter_map(brush).collect();
        }
        if sources.is_empty() {
            return Err(Refused::NotHere);
        }
    }
    let takes_peg = |to: &Id| scene.nodes.get(to).and_then(|n| scene.catalog.of(n)?.input(socket)) == Some(ValueType::Peg);
    if output == IMAGE && targets.iter().any(takes_peg)
        && let Some(layer) = scene.layer_of(from).filter(|_| scene.drawing_of(from).is_some())
    {
        // The other drawings on the layer have the same pegs.
        sources = ends(scene, layer);
    }
    if sources.iter().any(|from| targets.iter().any(|to| feeds(scene, to, from))) {
        return Err(Refused::Loop);
    }
    // Not everything on a layer has to have the input.
    let fits: Vec<(Id, Id, Result<()>)> = sources.iter().flat_map(|f| targets.iter().map(move |t| (f.clone(), t.clone(), check_wire(scene, f, output, t, socket)))).collect();
    if let Some(e) = fits.iter().find_map(|w| w.2.clone().err()).filter(|_| fits.iter().all(|w| w.2.is_err())) {
        return Err(e);
    }
    let fits: Vec<(Id, Id)> = fits.into_iter().filter(|w| w.2.is_ok()).map(|w| (w.0, w.1)).collect();
    let keep = |all: Vec<Id>, one: fn(&(Id, Id)) -> &Id| -> Vec<Id> { all.into_iter().filter(|id| fits.iter().any(|w| one(w) == id)).collect() };
    let (sources, targets) = (keep(sources, |w| &w.0), keep(targets, |w| &w.1));
    let mut b = Builder::new(scene);
    if output == TIMING && socket == TIMING && sources.iter().any(|from| scene.nodes.get(from).is_some_and(|n| n.draws())) {
        targets.iter().try_for_each(|to| b.follow_instead(to))?;
    }
    let before = b.unwire(|w| targets.contains(&w.to) && w.socket == socket);
    let own_layer = |id: &Id| scene.follows(id, 0).map(|f| f.0).or_else(|| scene.drawings_for(id).into_iter().find_map(|d| scene.layers.keys().find(|l| scene.placed_on(l).into_iter().any(|p| scene.drawing_of(p) == Some(d)))));
    if output == PEGS && targets.iter().any(|to| is_composite(scene, to)) {
        // Only the drawing's own, which it hands on with the picture.
        if sources.iter().any(|from| targets.iter().any(|to| scene.groups.contains_key(from) || parent(scene, from) != parent(scene, to))) {
            return Err(Refused::NotHere);
        }
    } else if output == PEGS {
        let layer = scene.placed_with(from).and_then(|p| scene.layer_of(p)).or_else(|| own_layer(from)).ok_or(Refused::NotHere)?;
        targets.iter().try_for_each(|to| b.use_pegs_of(layer, to, socket))?;
        return Ok(b.done("Connect"));
    }
    for from in &sources {
        // What only cuts or lights something else shouldn't also show by itself.
        if socket == MATTE {
            b.unwire(|w| w.is_image() && w.from == *from && w.automatic);
        }
        targets.iter().filter(|to| fits.iter().any(|w| w.0 == *from && w.1 == **to)).for_each(|to| b.wire_output(from, output, to, socket, false));
    }
    if output == IMAGE {
        targets.iter().filter(|to| takes_peg(to)).try_for_each(|to| b.use_pegs_in(to, socket))?;
    }
    before.iter().filter(|w| w.is_picture()).for_each(|w| b.restore_automatic(&w.from));
    Ok(b.done("Connect"))
}

/// The things that a wire can go to: all that is on a layer, or the thing itself.
pub fn ends(scene: &Scene, id: &Id) -> Vec<Id> {
    if scene.layers.contains_key(id) { scene.placed_on(id).into_iter().cloned().collect() } else { vec![id.clone()] }
}

/// Whether two different things are on the same layer. At most one of them is
/// active, so they can share an input.
fn beside(scene: &Scene, a: &Id, b: &Id) -> bool {
    a != b && scene.layer_of(a).is_some_and(|layer| Some(layer) == scene.layer_of(b))
}

/// Wires two things together, replacing the source's automatic wire. Something
/// that had no use yet takes over the place of its new input. Composites take
/// several wires. Any other input takes one, or several from things that share a
/// layer. This replaces the one before, whose source goes back to the group's
/// composite. A layer stands for everything on it.
pub fn connect(scene: &Scene, from: &Id, to: &Id, socket: &str) -> Transaction {
    let mut b = Builder::new(scene);
    for to in ends(scene, to) {
        for from in ends(scene, from) {
            b.connect(&from, &to, socket);
        }
    }
    b.done("Connect")
}

impl Builder {
    fn connect(&mut self, from: &Id, to: &Id, socket: &str) {
        // An effect on the whole group makes way, or the rest of the group would be gone.
        if self.scene.is_effect(to) && self.is_after_composite(to) && !self.is_after_composite(from) && parent(&self.scene, from).and_then(|home| self.composite(&home)).as_ref() != Some(from) {
            self.lift(to, &[]);
        }
        let scene = self.scene.clone();
        let places = self.unwire(|w| w.is_image() && w.from == *from && w.automatic);
        let is_output = scene.groups.contains_key(to);
        let several = takes_several(&scene, to);
        let replaced = self.unwire(|w| w.to == *to && w.socket == socket && !several && !beside(&scene, &w.from, from));
        if !is_output && !scene.wires.values().any(|w| w.is_image() && (w.to == *to || w.from == *to && !w.automatic)) {
            self.unwire(|w| w.is_image() && w.from == *to);
        }
        self.wire(from, to, socket, false);
        if !is_output && !self.scene.wires.values().any(|w| w.is_image() && w.from == *to) {
            for place in places.iter().filter(|p| p.to != *to && !feeds(&self.scene, &p.to, to)).collect::<Vec<_>>() {
                self.wire_once(to, &place.to, &place.socket, true);
            }
            self.restore_automatic(to);
        }
        // What the output showed was replaced on purpose, so that isn't put back.
        replaced.iter().filter(|_| !is_output).for_each(|w| self.restore_automatic(&w.from));
    }
}

/// Removes a wire. A row left with no output gets its automatic wire back,
/// unless that is the one being removed. Then it leaves the picture.
pub fn disconnect(scene: &Scene, wire_id: &Id) -> Result<Transaction> {
    let mut b = Builder::new(scene);
    let wire = get(&scene.wires, wire_id)?;
    b.push(Edit::Wire(wire_id.clone(), None));
    let uses_peg = || scene.nodes.get(&wire.to).is_some_and(|n| n.params.iter().any(|(key, v)| *key == wire.socket && read_peg_reference(v).is_some()));
    if (wire.output == PEGS || wire.output == IMAGE && uses_peg()) && !is_composite(scene, &wire.to) {
        // Without this, it would only be connected again.
        b.edit_node(&wire.to, |n| n.params.retain(|(key, _)| *key != wire.socket))?;
    }
    if !wire.automatic && wire.is_picture() {
        b.restore_automatic(&wire.from);
    }
    Ok(b.done("Disconnect"))
}
