mod keys;
mod marks;
mod stretches;
mod sound;

use crate::controls::{KEYED, paint_icon, ease_menu, paint_key};
use crate::graph::{Item, connect_to, label, layer_name, targets};
use crate::imports::Choice;
use crate::onion;
use crate::player::Player;
use crate::search::{Answer, Entry, Search, new_node};
use crate::sounds::Sounds;
use crate::tags;
use crate::theme;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Event, FontId, Key, KeyboardShortcut, Modifiers, Painter, PointerButton, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;
use studio_compiler::{Compiler, Icon, MediaKind, NodeKind, Pictures, Registry, Role};
use studio_model::commands::{self as cmd, Holds, Place};
use studio_model::{Block, Ease, Effect, Id, Key as Keyframe, Node, Preset, Scene, Tag, Transaction};

use keys::{Animated, Copied, node_keys};
use stretches::marker_menu;
pub use marks::Shows;

const NAMES: f32 = 190.0;
const RULER: f32 = 24.0;
const ROW: f32 = 24.0;
const WIDTHS: std::ops::RangeInclusive<f32> = 1.0..=60.0;
/// How long rows take to go to another place, in seconds.
const MOVING: f32 = 0.16;
/// How close to a keyframe counts as on it, in points.
const REACH: f32 = 6.0;

/// Something the user asked for on the timeline.
pub enum Action {
    Change(Result<Transaction, String>),
    /// Select a layer or group.
    Select(Id),
    /// Add a type of node to the drawing that a layer shows.
    Part { layer: Id, kind: String },
    /// Ask for files, and put them on a layer. Without one they get a layer.
    Import { what: Choice, layer: Option<Id>, frame: i32 },
    /// Whether to refer to files instead of copying them.
    Refer(bool),
    /// Selects a node inside a drawing on a layer, or one in the graph.
    Inside { layer: Option<Id>, node: Id },
    /// Adds an empty layer or group above a row, or at the front.
    New { what: NewRow, above: Option<Id> },
    Say(String),
}

/// An empty row to add.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NewRow {
    Layer,
    Group,
}

impl NewRow {
    pub fn label(self) -> &'static str {
        match self {
            NewRow::Layer => "New layer",
            NewRow::Group => "New group",
        }
    }
    pub fn icon(self) -> &'static Icon {
        match self {
            NewRow::Layer => &theme::icons::LAYER,
            NewRow::Group => &theme::icons::NEW_GROUP,
        }
    }
    /// These work everywhere in the program.
    pub fn keys(self) -> KeyboardShortcut {
        let key = match self {
            NewRow::Layer => Key::N,
            NewRow::Group => Key::G,
        };
        KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), key)
    }
}

/// Entries of a menu that add an empty layer or group, also in a drawing.
fn new_rows(ui: &mut Ui, above: Option<&Id>, scene: &Scene, actions: &mut Vec<Action>) {
    let inside = above.and_then(|id| scene.groups.get(id).filter(|_| scene.placed_with(id).is_some()));
    for what in [NewRow::Layer, NewRow::Group] {
        let button = match inside {
            Some(group) => egui::Button::new(format!("{} in \"{}\"", what.label(), group.name)),
            None => egui::Button::new(what.label()).shortcut_text(ui.ctx().format_shortcut(&what.keys())),
        };
        if ui.add(button).clicked() {
            actions.push(Action::New { what, above: above.cloned() });
            ui.close();
        }
    }
}

/// What the timeline shows.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub scene: &'a Scene,
    pub compiler: &'a Compiler,
    pub registry: &'a Registry,
    /// The layer that tools work on, or a group.
    pub selected: Option<&'a Id>,
    /// The drawing whose inside was clicked last. New things go in there.
    pub within: Option<&'a Id>,
    /// The node that they work on.
    pub node: Option<&'a Id>,
    /// Layers and groups that are left out of the picture.
    pub bypassed: &'a HashSet<Id>,
    pub page: [u32; 2],
    /// The sound files that have been read, and the frames per second.
    pub sounds: &'a Sounds,
    pub rate: [u32; 2],
    /// Whether importing only refers to files.
    pub refers: bool,
}

impl Look<'_> {
    /// The frame that something is on while the scene shows another one, which is an
    /// earlier one where its picture is held.
    fn at(&self, id: &Id, frame: i32) -> i32 {
        self.compiler.shown_frame(self.scene, id, frame)
    }
    /// The same for something new to draw on, which goes to the selected layer or to
    /// what gathers the drawings beside it.
    fn drawn_at(&self, frame: i32) -> i32 {
        if let Some(layer) = self.selected.filter(|id| self.scene.layers.contains_key(*id)) {
            return self.at(layer, frame);
        }
        cmd::composite(self.scene, &above(self.scene, self.selected).0).map_or(frame, |id| self.at(&id, frame))
    }
}

/// Which frames show the same picture of a layer or group. Without one, or for an
/// effect, this is about all drawings.
pub fn pictures(compiler: &Compiler, scene: &Scene, of: Option<&Id>) -> Pictures {
    compiler.pictures(scene, of.filter(|id| cmd::layer_holds(scene, id) != Some(Holds::Effects)))
}

/// What the mouse is doing. Frames are where it started.
enum Mode {
    Nothing,
    Resize { block: Id },
    Trim { block: Id },
    /// Changing on which frame of its block a cel starts.
    Cel { block: Id, start: i32 },
    /// Moving the selected blocks. With `held` the button is down. Otherwise a
    /// click ends it.
    Blocks { from: i32, copy: bool, held: bool },
    Keys { from: i32, copy: bool, held: bool },
    /// Moving the selected sounds.
    Sounds { from: i32 },
    SoundEnd { id: Id },
    SoundStart { id: Id },
    Row { id: Id },
    /// The start is in points from the first frame of the first row.
    Box { from: Vec2 },
}

/// Something on the tracks, under the pointer.
#[derive(Clone, Debug, PartialEq)]
enum Hit {
    /// All keys of a node on one frame of its block.
    Key { node: Id, local: i32, frame: i32 },
    End(Id),
    Start(Id),
    Cel { block: Id, start: i32 },
    Block(Id),
    Sound(Id),
    SoundEnd(Id),
    SoundStart(Id),
}

/// What the Delete key is for.
#[derive(Clone, Copy, PartialEq)]
enum Chosen {
    Nothing,
    Blocks,
    Keys,
    Sounds,
    Row,
}

/// The timeline panel. It shows layers and what is on them, as described in
/// `TIMELINE.md`.
pub struct Timeline {
    /// The width of a frame in points.
    width: f32,
    scroll: Vec2,
    /// Where each row starts, from the first one down, and after them the end. Then
    /// where each one is cut off.
    tops: Vec<f32>,
    ends: Vec<f32>,
    /// Groups whose rows are hidden.
    closed: HashSet<Id>,
    /// Layers whose groups were opened, to show every node in them. Until someone
    /// says so, a layer is only open if something in its groups has keyframes.
    opened: HashSet<Id>,
    /// The frame when the panel was last drawn, to notice when it changes.
    frame: i32,
    /// The frame whose drawings can be open. It stays while playing, so that the rows do.
    shown: i32,
    /// Make the whole scene fit the next time the panel is drawn.
    fit: bool,
    /// Something from another panel, for then.
    wanted: Option<Item>,
    mode: Mode,
    /// What the drag has led to so far. It stays at the last change that fits.
    change: Option<Transaction>,
    /// Ignore the mouse until its buttons are released.
    ignore: bool,
    blocks: HashSet<Id>,
    /// Nodes, and frames of their blocks.
    keys: HashSet<(Id, i32)>,
    chosen: Chosen,
    sounds: sound::Selected,
    /// Copied blocks and the layers they were on.
    copied: Vec<(Block, Id)>,
    /// Copied keyframes, if those were copied last.
    copied_keys: Copied,
    adding: Option<Adding>,
    renaming: Option<(Id, String, bool)>,
    /// The frame and row where the menu was opened.
    menu: (i32, Option<Id>),
    /// The node of that row, if it is one for keyframes.
    menu_node: Option<Id>,
    pub shows: Shows,
    pub onion: onion::Settings,
    /// The frame that the menu of the markers is for.
    marked: i32,
    /// Whether that menu is for the lane with fixed markers.
    marked_fixed: bool,
    /// The playhead is being dragged by its handle between the markers.
    moving_head: bool,
    hovered: bool,
}

/// A list that is open, until something in it is picked.
struct Adding {
    search: Search,
    /// Where to put it, unless that is the current frame.
    frame: Option<i32>,
    what: List,
}

/// What such a list is of.
#[derive(Clone)]
enum List {
    /// Things to add.
    New,
    /// Nodes to place again.
    Existing,
    /// What this can be connected to.
    Targets(Id),
}

/// Something to add.
enum New {
    Drawing,
    Preset(Id),
    Layer,
    Group,
    /// A picture from a file.
    Bitmap,
    Sound,
    Node(Node),
}

impl New {
    fn of(item: &Item, look: Look, frame: i32) -> Option<New> {
        Some(match item {
            Item::Preset(id) if *id == Preset::drawing_id() => New::Drawing,
            Item::Preset(id) => New::Preset(id.clone()),
            Item::Kind(kind) if kind == cmd::BITMAP => New::Bitmap,
            Item::Kind(kind) => New::Node(new_node(look.registry.newest(kind)?, look.page, frame)),
        })
    }
}

/// Commands that have both a shortcut and a place in a menu.
#[derive(Clone, Copy, PartialEq)]
enum Command {
    Add,
    Place,
    Delete,
    Duplicate,
    Copy,
    Cut,
    Paste,
    Rename,
    All,
}

#[derive(Debug, PartialEq)]
struct Row<'a> {
    /// A layer or a group. For a row with keyframes, the one that it belongs to.
    id: &'a Id,
    name: Cow<'a, str>,
    depth: usize,
    /// For a group, whether it is open.
    group: Option<bool>,
    /// The same for a layer with groups on it, such as drawings.
    opens: Option<bool>,
    /// If this is a row with keyframes, the nodes they belong to.
    nodes: Vec<Animated<'a>>,
    /// The frame of the scene from which its blocks count, which isn't the first one
    /// inside of a drawing.
    shift: i32,
    /// The frames on which it shows, if it is inside of one.
    span: Option<(i32, i32)>,
    /// The layer that this is below, if it is for something in a drawing there.
    region: Option<&'a Id>,
    /// For how many of those rows a layer keeps room.
    reserve: usize,
}

/// The visible rows, from front to back.
fn rows<'a>(scene: &'a Scene, closed: &HashSet<Id>) -> Vec<Row<'a>> {
    let mut out = vec![];
    // A damaged scene could contain a group inside itself.
    let mut seen = HashSet::new();
    let mut stack: Vec<(&Id, usize)> = vec![];
    if let Some(root) = scene.groups.get(&Id::root()) {
        stack.extend(root.rows.iter().rev().map(|id| (id, 0)));
    }
    while let Some((id, depth)) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(group) = scene.groups.get(id) {
            let open = !closed.contains(id);
            out.push(Row { group: Some(open), ..Row::new(id, &*group.name, depth) });
            stack.extend(group.rows.iter().filter(|_| open).rev().map(|id| (id, depth + 1)));
        } else if let Some(layer) = scene.layers.get(id) {
            out.push(Row::new(id, &*layer.name, depth));
        }
    }
    out
}

/// Every layer, from front to back.
pub fn layers(scene: &Scene) -> Vec<&Id> {
    rows(scene, &HashSet::new()).into_iter().filter(|r| r.group.is_none()).map(|r| r.id).collect()
}

/// The scene frames within `range` where a block starts showing a cel, and
/// whether each is a repeat.
fn cel_starts(block: &Block, range: Range<i32>) -> Vec<(i32, &Id, bool)> {
    let length = i64::from(block.content_length);
    let (from, to) = (i64::from(range.start.max(block.start)), i64::from(range.end.min(block.end())));
    if length < 1 || from >= to {
        return vec![];
    }
    let start = i64::from(block.start);
    let rounds = if block.looping { (from - start) / length..(to - 1 - start) / length + 1 } else { 0..1 };
    let cels = block.cels.iter().filter(|(at, _)| (0..length).contains(&i64::from(*at)));
    rounds
        .flat_map(|round| cels.clone().map(move |(at, cel)| (start + round * length + i64::from(*at), cel, round > 0)))
        .filter(|(frame, ..)| (from..to).contains(frame))
        .map(|(frame, cel, repeat)| (frame as i32, cel, repeat))
        .collect()
}

/// How many frames apart to put numbers on the ruler.
fn number_spacing(width: f32) -> i32 {
    [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 5000].into_iter().find(|n| *n as f32 * width >= 36.0).unwrap_or(10000)
}

/// What a block is called: the name of its group, or the type of its node.
fn block_name(look: Look, block: &Block) -> String {
    if let Some(group) = look.scene.groups.get(&block.places) {
        return group.name.clone();
    }
    look.scene.nodes.get(&block.places).map_or("missing".into(), |n| label(look.registry, n))
}

fn row_name<'a>(scene: &'a Scene, id: &Id) -> Option<&'a str> {
    scene.layers.get(id).map(|l| &*l.name).or(scene.groups.get(id).map(|g| &*g.name))
}

/// The name itself, or with the first number that makes it new.
pub fn free_name(scene: &Scene, base: &str) -> String {
    let used = |name: &String| scene.layers.values().any(|l| l.name == *name) || scene.groups.values().any(|g| g.name == *name);
    std::iter::once(base.to_string()).chain((2..).map(|n| format!("{base} {n}"))).find(|n| !used(n)).unwrap_or_default()
}

/// The frames of the scene where a block shows keyframes, with their frame in
/// the block, and whether each is a repeat.
fn key_frames(scene: &Scene, block: &Block) -> Vec<(i32, i32, bool)> {
    let Some(node) = scene.nodes.get(&block.places) else { return vec![] };
    // An effect that is always active goes on after its only block, and so do its
    // keyframes.
    let alone = || scene.blocks.values().filter(|b| b.places == block.places).count() == 1;
    let on = !block.looping && scene.is_always_active(&block.places) && alone();
    node_keys(node, Some(block), on)
}

/// The type of the keyframes of a node on a frame of its block. With several
/// types, it is the one that stands out the most.
fn ease_at(scene: &Scene, node: &Id, frame: i32) -> Option<Ease> {
    scene.nodes.get(node)?.keys.values().flatten().filter(|k| k.frame == frame).map(|k| k.ease).max()
}

/// Which drawing shows from which frame of the scene on, where a node decides
/// that, and whether it exists.
fn timed<'a>(scene: &'a Scene, block: &Block) -> Option<Vec<(i32, &'a str, bool)>> {
    let (_, by) = scene.timed_by(&block.places)?;
    let all: Vec<(i32, &str)> = by.timings().iter().filter_map(studio_model::timing).collect();
    let until = |i: usize| all.get(i + 1).map_or(i32::MAX, |n| n.0);
    let here = all.iter().enumerate().filter(|(i, (from, _))| *from < block.end() && until(*i) > block.start);
    Some(here.map(|(_, (from, name))| ((*from).max(block.start), *name, scene.cel_named(&block.places, name).is_some())).collect())
}

fn layer_of<'a>(scene: &'a Scene, block: &Id) -> Option<&'a Id> {
    scene.layers.iter().find(|(_, l)| l.blocks.contains(block)).map(|(id, _)| id)
}

/// Adds a keyframe to an effect: for the settings that are animated already, or
/// else for all of them. `only` picks one setting.
pub fn insert_keys(scene: &Scene, registry: &Registry, effect: Option<Effect>, only: Option<&str>) -> Result<Transaction, String> {
    let effect = effect.ok_or("Select an effect that is on this frame to add a keyframe")?;
    let all = registry.numbers(&effect);
    let animated = |name: &str| effect.node.keys.contains_key(name);
    let any = !effect.node.keys.is_empty();
    // Points belong together, so a keyframe for one is for all of them.
    let points = all.iter().any(|v| v.1.is_none() && animated(&v.0));
    let wanted = all.iter().filter(|v| only.map_or(!any || animated(&v.0) || (points && v.1.is_none()), |o| o == v.0));
    let values: Vec<(&str, f32)> = wanted.map(|v| (&*v.0, v.2)).collect();
    let lists = registry.lists(&effect);
    // What a tool made is what somebody wants to animate first.
    let lists: Vec<_> = lists.into_iter().filter(|l| only.map_or(!any || animated(l.0), |o| o == l.0)).collect();
    if values.is_empty() && lists.is_empty() {
        return Err("This effect has nothing to animate".into());
    }
    let start = if values.is_empty() { Ok(Transaction::new("Add keyframe", vec![])) } else { cmd::add_keys(scene, effect.id, &values, effect.frame) };
    let all = lists.iter().fold(start, |t, (name, list)| t?.then(scene, |s| cmd::add_list_key(s, effect.id, name, list, effect.frame)));
    all.map_err(|e| e.to_string())
}

/// Where a new row goes: in front of the selected one, or into it if it's a group.
pub fn above(scene: &Scene, selected: Option<&Id>) -> (Id, Option<Place>) {
    match selected {
        Some(id) if scene.groups.contains_key(id) => (id.clone(), None),
        Some(id) => (cmd::parent(scene, id).unwrap_or(Id::root()), Some(Place::Above(id.clone()))),
        None => (Id::root(), None),
    }
}

/// Moves something that was just added to its place.
pub fn placed(scene: &Scene, added: (Transaction, Id), place: Option<Place>) -> Result<(Transaction, Id), cmd::Refused> {
    let (t, id) = added;
    let Some(place) = place else { return Ok((t, id)) };
    let label = t.label.clone();
    let t = t.then(scene, |s| cmd::move_row(s, &id, &place))?;
    Ok((Transaction { label, ..t }, id))
}

/// Starts a drawing on a layer with a node in it, which can be one that decides which
/// cels show. Returns the layer and the node.
fn drawing_here(scene: &Scene, layer: &Id, frame: i32, node: &Node, times: bool) -> Result<(Transaction, Option<Id>, Id), cmd::Refused> {
    let (first, block) = cmd::add_drawing(scene, layer, frame)?;
    let after = scene.with(&first);
    let group = after.blocks[&block].places.clone();
    if times {
        let mut found = None;
        let all = first.then(scene, |s| cmd::add_timing(s, &group, node.clone()).map(|(t, id)| {
            found = Some(id);
            t
        }))?;
        return Ok((all, Some(layer.clone()), found.ok_or(cmd::Refused::NotHere)?));
    }
    let part = after.nodes_in(&group).into_iter().find(|n| after.nodes[*n].kind == node.kind).cloned();
    let (all, part) = match part {
        Some(part) => (first, part),
        None => {
            let (t, id) = cmd::add_part(&after, &group, node.clone())?;
            (first.then(scene, |_| Ok(t))?, id)
        }
    };
    Ok((all, Some(layer.clone()), part))
}

/// A node that a drawing has or could get.
pub struct Part<'a> {
    pub kind: &'a NodeKind,
    /// See `Node::part`.
    pub part: String,
    pub name: String,
    /// The node, if it is there.
    pub node: Option<Id>,
}

/// What can be added to a drawing, for a menu. A type that is there already can come
/// again, with drawings of its own. Returns the one that was picked.
pub fn part_buttons(ui: &mut Ui, registry: &Registry) -> Option<String> {
    let mut picked = None;
    for kind in registry.newest_types().filter(|t| t.in_drawing()) {
        if ui.button(kind.label()).on_hover_text(format!("{}. It only goes into the drawing on this frame", kind.about())).clicked() {
            picked = Some(kind.id().to_string());
        }
    }
    picked
}

/// The nodes that the drawing on a frame of a layer can have, one of each type and any
/// more of them that are there. A node that is on a layer by itself has none.
pub fn parts<'a>(registry: &'a Registry, scene: &Scene, layer: &Id, frame: i32) -> Vec<Part<'a>> {
    let drawing = scene.active_block(layer, frame).map(|a| &a.block.places).filter(|p| scene.groups.contains_key(*p) && scene.drawing_of(p).is_some());
    let Some(group) = drawing else { return vec![] };
    let has: Vec<(&Id, &Node)> = scene.nodes_in(group).into_iter().filter_map(|n| Some((n, &**scene.nodes.get(n)?))).filter(|(_, n)| n.drawing.is_some()).collect();
    let mut out = vec![];
    for kind in registry.newest_types().filter(|t| t.in_drawing()) {
        let node = |part: &str| has.iter().find(|(_, n)| n.part() == part).map(|n| n.0.clone());
        out.push(Part { kind, part: kind.id().into(), name: kind.label().into(), node: node(kind.id()) });
        let more = has.iter().filter(|(_, n)| n.kind == kind.id() && n.own.is_some());
        out.extend(more.map(|(id, n)| Part { kind, name: label(registry, n), part: n.part(), node: Some((*id).clone()) }));
    }
    out
}

/// The length of the first block of a node from the graph, in frames.
const PLACED: i32 = 24;

/// What can be placed on the timeline: what is only in the graph of a group, and again
/// what its layers have.
fn placeable(look: Look, group: &Id) -> Vec<(Entry, Id)> {
    let scene = look.scene;
    let Some(record) = scene.groups.get(group) else { return vec![] };
    let mut out: Vec<(Entry, Id)> = vec![];
    // Several nodes of one type are told apart by what they change.
    let input = |id: &Id| {
        let from = &scene.wires.values().find(|w| w.is_image() && w.to == *id)?.from;
        row_name(scene, from).map(String::from).or_else(|| Some(label(look.registry, scene.nodes.get(from)?)))
    };
    for id in &record.nodes {
        let Some(node) = scene.nodes.get(id) else {
            out.extend(scene.groups.get(id).map(|g| (Entry::new("Only in the graph", &g.name), id.clone())));
            continue;
        };
        let effect = look.registry.get(&node.kind, node.kind_version).is_some_and(|t| !matches!(t.role(), Role::Composite | Role::Value));
        if effect && (!node.draws() || node.drawing.is_some()) {
            let name = label(look.registry, node);
            let same = record.nodes.iter().filter(|n| scene.nodes.get(n).is_some_and(|n| n.kind == node.kind)).count();
            let name = input(id).filter(|_| same > 1).map_or(name.clone(), |from| format!("{name} on {from}"));
            out.push((Entry::new("Only in the graph", &name), id.clone()));
        }
    }
    for row in &record.rows {
        let blocks = scene.layers.get(row).into_iter().flat_map(|l| &l.blocks).filter_map(|b| scene.blocks.get(b));
        for block in blocks {
            if !out.iter().any(|o| o.1 == block.places) {
                let name = match scene.nodes.get(&block.places) {
                    Some(node) => format!("{} ({})", label(look.registry, node), scene.layers[row].name),
                    None => block_name(look, block),
                };
                out.push((Entry::new("On the timeline", &name), block.places.clone()));
            }
        }
    }
    out
}

/// The colors to tag a layer, a group or a node with.
fn tag_row(ui: &mut Ui, scene: &Scene, id: &Id, actions: &mut Vec<Action>) {
    let picked = ui.scope(|ui| tags::row(ui, "", &[scene.tag(id)]));
    picked.response.on_hover_text("What is tagged shows over the picture while its group or drawing is selected. The first tagged node in a drawing is what gets selected");
    if let Some(tag) = picked.inner {
        actions.push(Action::Change(cmd::set_tagged(scene, std::slice::from_ref(id), tag).map_err(|e| e.to_string())));
        ui.close();
    }
}

/// How far from the right of a row its tag is, which leaves room for the button
/// of the onion skin.
const TAG: f32 = 30.0;

fn paint_tag(painter: &Painter, row: Rect, tag: Tag) {
    tags::paint_dot(painter, pos2(row.right() - TAG, row.center().y), 4.0, tags::color(tag));
}

/// What the list of things to add calls a layer with pictures.
const BITMAP: &str = "Bitmap";

impl Timeline {
    pub fn new() -> Timeline {
        Timeline {
            width: 12.0,
            scroll: Vec2::ZERO,
            closed: HashSet::new(),
            opened: HashSet::new(),
            frame: 0,
            shown: 0,
            fit: true,
            mode: Mode::Nothing,
            change: None,
            ignore: false,
            blocks: HashSet::new(),
            keys: HashSet::new(),
            chosen: Chosen::Nothing,
            sounds: sound::Selected::default(),
            copied: vec![],
            copied_keys: Copied::default(),
            adding: None,
            renaming: None,
            menu: (0, None),
            menu_node: None,
            shows: Shows::default(),
            onion: onion::Settings::default(),
            marked_fixed: false,
            moving_head: false,
            marked: 0,
            hovered: false,
            wanted: None,
            tops: vec![],
            ends: vec![],
        }
    }

    /// Adds something on the current frame, the next time this is drawn.
    pub fn want(&mut self, item: Item) {
        self.wanted = Some(item);
    }

    pub fn fit(&mut self) {
        self.fit = true;
    }

    /// Shows what is in a group.
    pub fn open_group(&mut self, id: &Id) {
        self.closed.remove(id);
    }

    /// Whether the user opened a layer, to see what is in its drawings.
    pub fn is_open(&self, layer: &Id) -> bool {
        self.opened.contains(layer)
    }
    #[cfg(test)]
    pub fn open_layer(&mut self, layer: &Id) {
        self.opened.insert(layer.clone());
    }

    fn select_blocks(&mut self, ids: impl IntoIterator<Item = Id>) {
        self.blocks = ids.into_iter().collect();
        self.keys.clear();
        self.sounds.ids.clear();
        self.chosen = if self.blocks.is_empty() { Chosen::Nothing } else { Chosen::Blocks };
    }

    pub fn ui(&mut self, ui: &mut Ui, look: Look, player: &mut Player) -> Vec<Action> {
        let mut actions = vec![];
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let markers = self.marks_height();
        let split = pos2((rect.left() + NAMES).min(rect.center().x), rect.top() + markers + RULER);
        let across = |top: f32, height: f32| Rect::from_min_max(pos2(split.x, top), pos2(rect.right(), top + height));
        let ruler = across(rect.top() + markers, RULER);
        let names = Rect::from_min_max(pos2(rect.left(), split.y), pos2(split.x, rect.bottom()));
        let tracks = Rect::from_min_max(split, rect.max);
        if !tracks.is_positive() {
            return actions;
        }
        let scene = look.scene;
        self.blocks.retain(|id| scene.blocks.contains_key(id));
        self.check_sounds(look);
        self.keys.retain(|(node, frame)| scene.nodes.get(node).is_some_and(|n| n.keys.values().flatten().any(|k| k.frame == *frame)));
        if self.renaming.as_ref().is_some_and(|r| !scene.layers.contains_key(&r.0) && !scene.groups.contains_key(&r.0)) {
            self.renaming = None;
        }
        if !player.playing() {
            self.shown = player.frame();
        }
        let rows = self.rows(look);
        self.lay_out(&rows, Some(ui.ctx()));
        self.navigate(ui, rect, tracks, player);
        let frames = self.frame_at(tracks.left(), tracks)..self.frame_at(tracks.right(), tracks) + 1;
        self.hovered = ui.rect_contains_pointer(rect);

        let pointer = ui.input(|i| i.pointer.latest_pos());
        let mut commands: Vec<Command> = vec![];
        if self.hovered && self.adding.is_none() && ui.memory(|m| m.focused().is_none()) {
            self.keyboard(ui, &mut commands);
        }
        let response = ui.interact(tracks, ui.scope_id().with("tracks"), Sense::click_and_drag());
        let hit = pointer.filter(|p| tracks.contains(*p) && response.contains_pointer()).and_then(|p| self.hit(scene, &rows, tracks, p));
        self.mouse(ui, look, &rows, tracks, names, &response, pointer, hit.as_ref(), player, &mut actions);

        // Shows the scene as the drag will leave it.
        let preview = self.change.as_ref().map(|t| scene.with(t));
        let shown = Look { scene: preview.as_ref().unwrap_or(scene), ..look };
        let shown_rows = if preview.is_some() && !matches!(self.mode, Mode::Row { .. }) { self.rows(shown) } else { rows };
        if preview.is_some() {
            self.lay_out(&shown_rows, None);
        }
        self.paint_tracks(&ui.painter_at(tracks), tracks, frames.clone(), shown, &shown_rows, player, ui);
        if let (Mode::Box { from }, Some(p)) = (&self.mode, pointer) {
            let area = Rect::from_two_pos(tracks.min - self.scroll + *from, p).intersect(tracks);
            ui.painter_at(tracks).rect(area, 0.0, Color32::from_white_alpha(14), Stroke::new(1.0, Color32::from_white_alpha(140)), StrokeKind::Inside);
        }
        let typed = commands.len();
        let menu = response.context_menu(|ui| self.track_menu(ui, look, &mut commands, &mut actions));
        if let (Some(menu), Some(adding)) = (menu, &mut self.adding) {
            adding.search.beside(menu.response.rect);
        }
        let from_menu = typed..commands.len();
        self.names(ui, names, look, &shown_rows, &mut commands, &mut actions);
        self.ruler(ui, ruler, frames.clone(), scene, player);
        if markers > 0.0 {
            self.markers(ui, across(rect.top(), markers), frames, look, player, &mut actions);
        }
        self.corner(ui, Rect::from_min_max(rect.min, split), look.within.or(look.selected), &mut actions);
        // Dragging on the ruler shouldn't make it jump.
        if !player.playing() {
            self.frame = player.frame();
        }
        let line = Stroke::new(1.0, theme::LINE);
        ui.painter().vline(split.x, rect.y_range(), line);
        ui.painter().hline(rect.x_range(), split.y, line);

        for (i, command) in commands.into_iter().enumerate() {
            self.run(ui, command, look, player, pointer.unwrap_or(tracks.center()), tracks, &mut actions);
            if let Some(adding) = self.adding.as_mut().filter(|_| from_menu.contains(&i)) {
                adding.frame = Some(self.menu.0);
            }
        }
        self.add_menu(ui, look, player.frame(), &mut actions);
        self.take_dropped(ui, look, &shown_rows, tracks, names, &mut actions);
        actions
    }

    fn keyboard(&mut self, ui: &Ui, commands: &mut Vec<Command>) {
        ui.input_mut(|i| {
            if !matches!(self.mode, Mode::Nothing) {
                if i.consume_key(Modifiers::NONE, Key::Escape) {
                    (self.mode, self.change, self.ignore) = (Mode::Nothing, None, true);
                }
                return;
            }
            // The system turns Ctrl+C, Ctrl+X and Ctrl+V into these.
            i.events.retain(|e| {
                let command = match e {
                    Event::Copy => Command::Copy,
                    Event::Cut => Command::Cut,
                    Event::Paste(_) => Command::Paste,
                    _ => return true,
                };
                commands.push(command);
                false
            });
            let all = [
                (Modifiers::COMMAND, Key::D, Command::Duplicate),
                (Modifiers::SHIFT, Key::D, Command::Duplicate),
                (Modifiers::COMMAND, Key::A, Command::All),
                (Modifiers::SHIFT, Key::A, Command::Add),
                (Modifiers::SHIFT, Key::P, Command::Place),
                (Modifiers::NONE, Key::X, Command::Delete),
                (Modifiers::NONE, Key::Delete, Command::Delete),
                (Modifiers::NONE, Key::Backspace, Command::Delete),
                (Modifiers::NONE, Key::F2, Command::Rename),
            ];
            commands.extend(all.into_iter().filter(|(modifiers, key, _)| i.consume_key(*modifiers, *key)).map(|c| c.2));
        });
    }

    /// The row at a height, if there is one.
    fn row_at<'a>(&self, rows: &'a [Row<'a>], area: Rect, y: f32) -> Option<&'a Row<'a>> {
        self.index_at(rows, area, y).map(|i| &rows[i])
    }
    fn index_at(&self, rows: &[Row], area: Rect, y: f32) -> Option<usize> {
        let shows = |i: &usize| self.row_rect(*i, area).intersect(self.visible(*i, area)).y_range();
        (0..rows.len()).find(|i| shows(i).contains(y) && y < shows(i).max)
    }

    /// A row's own frames are where this area has them. See [`Row::shift`].
    fn shifted(&self, row: &Row, area: Rect) -> Rect {
        area.translate(vec2(row.shift as f32 * self.width, 0.0))
    }

    fn hit(&self, scene: &Scene, rows: &[Row], area: Rect, p: Pos2) -> Option<Hit> {
        let index = self.index_at(rows, area, p.y)?;
        let row = &rows[index];
        if !row.nodes.is_empty() {
            let away = |frame: i32| (self.x(frame, area) + self.width / 2.0 - p.x).abs();
            let near = row.keys(scene).into_iter().filter(|k| !k.3 && away(k.1) < REACH).min_by(|a, b| away(a.1).total_cmp(&away(b.1)))?;
            return Some(Hit::Key { node: near.0.clone(), local: near.2, frame: near.1 });
        }
        let place = self.row_rect(index, area);
        let area = self.shifted(row, area);
        if let Some(hit) = self.sound_hit(scene, row.id, place, area, p) {
            return Some(hit);
        }
        let blocks = || scene.layers.get(row.id).into_iter().flat_map(|l| &l.blocks).filter_map(|id| Some((id, scene.blocks.get(id)?)));
        let middle = |frame: i32| self.x(frame, area) + self.width / 2.0;
        let mut near = None;
        for (_, block) in blocks() {
            for (frame, local, repeat) in key_frames(scene, block) {
                let d = (middle(frame) - p.x).abs();
                if !repeat && d < REACH && near.as_ref().is_none_or(|(n, _)| d < *n) {
                    near = Some((d, Hit::Key { node: block.places.clone(), local, frame: frame + row.shift }));
                }
            }
        }
        if let Some((_, hit)) = near {
            return Some(hit);
        }
        // Narrower when frames are, so that the rest of a short block stays free.
        let grip = (self.width * 0.4).clamp(3.0, 8.0);
        let (id, block) = blocks().find(|(_, b)| {
            // The end can be grabbed from just outside.
            let after = blocks().any(|(_, o)| o.start == b.end());
            p.x >= self.x(b.start, area) && p.x < self.x(b.end(), area) + if after { 0.0 } else { 3.0 }
        })?;
        let (left, right) = (self.x(block.start, area), self.x(block.end(), area));
        if p.x > right - grip {
            return Some(Hit::End(id.clone()));
        }
        if p.x < left + grip && right - left > 3.0 * grip {
            return Some(Hit::Start(id.clone()));
        }
        if !block.looping || p.x < self.x(block.start.saturating_add(block.content_length), area) {
            let start = block.cels.iter().map(|c| c.0).find(|f| *f > 0 && (self.x(block.start.saturating_add(*f), area) - p.x).abs() < grip.min(4.0));
            if let Some(start) = start {
                return Some(Hit::Cel { block: id.clone(), start });
            }
        }
        Some(Hit::Block(id.clone()))
    }

    #[expect(clippy::too_many_arguments)]
    fn mouse(
        &mut self,
        ui: &Ui,
        look: Look,
        rows: &[Row],
        area: Rect,
        names: Rect,
        response: &egui::Response,
        pointer: Option<Pos2>,
        hit: Option<&Hit>,
        player: &mut Player,
        actions: &mut Vec<Action>,
    ) {
        let (down, pressed, cancel, origin, modifiers) = ui.input(|i| {
            (i.pointer.any_down(), i.pointer.primary_pressed(), i.pointer.secondary_pressed(), i.pointer.press_origin(), i.modifiers)
        });
        let Some(pointer) = pointer else { return };
        if self.ignore {
            self.ignore = down || ui.input(|i| i.pointer.any_released());
            return;
        }
        let scene = look.scene;
        if let Mode::Nothing = self.mode {
            self.start(ui, scene, rows, area, response, pointer, origin, hit, modifiers, player, actions);
            return;
        }
        if cancel {
            (self.mode, self.change, self.ignore) = (Mode::Nothing, None, true);
            return;
        }
        let result = self.drag(scene, rows, area, names, pointer, modifiers, player.length());
        match result {
            Some(Ok(t)) => self.change = Some(t),
            // It doesn't fit here, so it stays where it last did.
            Some(Err(_)) => {}
            None => self.change = None,
        }
        let held = !matches!(self.mode, Mode::Blocks { held: false, .. } | Mode::Keys { held: false, .. });
        ui.set_cursor_icon(match self.mode {
            Mode::Resize { .. } | Mode::Trim { .. } | Mode::Cel { .. } | Mode::SoundEnd { .. } | Mode::SoundStart { .. } => CursorIcon::ResizeHorizontal,
            Mode::Box { .. } => CursorIcon::Default,
            _ => CursorIcon::Grabbing,
        });
        if if held { down } else { !pressed } {
            ui.request_repaint();
            return;
        }
        self.ignore = down;
        match std::mem::replace(&mut self.mode, Mode::Nothing) {
            Mode::Box { from } => {
                let area_picked = Rect::from_two_pos(area.min - self.scroll + from, pointer);
                self.box_select(scene, rows, area, area_picked, modifiers.shift);
            }
            Mode::Keys { from, .. } => {
                if let Some(t) = self.change.take() {
                    let by = self.frame_at(pointer.x, area) - from;
                    self.keys = self.keys.iter().map(|(n, f)| (n.clone(), f.saturating_add(by))).collect();
                    actions.push(Action::Change(Ok(t)));
                }
            }
            _ => {
                if let Some(t) = self.change.take().filter(|t| !t.edits.is_empty()) {
                    // Copies become the selection.
                    let new = t.edits.iter().filter_map(|e| match e {
                        studio_model::Edit::Block(id, Some(_)) if !scene.blocks.contains_key(id) => Some(id.clone()),
                        _ => None,
                    });
                    let new: Vec<Id> = new.collect();
                    if !new.is_empty() {
                        self.select_blocks(new);
                    }
                    // The layer they ended up on.
                    if let Some(layer) = self.blocks.iter().next().and_then(|b| layer_of(&scene.with(&t), b).cloned()) {
                        actions.push(Action::Change(Ok(t)));
                        actions.push(Action::Select(layer));
                    } else {
                        actions.push(Action::Change(Ok(t)));
                    }
                }
            }
        }
    }

    /// What the drag does to the scene at this point.
    #[expect(clippy::too_many_arguments)]
    fn drag(&self, scene: &Scene, rows: &[Row], area: Rect, names: Rect, p: Pos2, modifiers: Modifiers, length: i32) -> Option<Result<Transaction, cmd::Refused>> {
        // The nearest edge between frames, for the ends of blocks.
        let edge = ((p.x - area.left() + self.scroll.x) / self.width).round() as i32;
        let frame = self.frame_at(p.x, area);
        let neighbors = |id: &Id| {
            let others = layer_of(scene, id).and_then(|l| scene.layers.get(l)).into_iter().flat_map(|l| &l.blocks).filter(move |b| *b != id);
            others.filter_map(|b| scene.blocks.get(b)).collect::<Vec<_>>()
        };
        let shift = |layer: &Id| rows.iter().find(|r| r.id == layer && r.nodes.is_empty()).map_or(0, |r| r.shift);
        let own = |id: &Id| layer_of(scene, id).map_or(0, shift);
        match &self.mode {
            Mode::Nothing | Mode::Box { .. } => None,
            Mode::Sounds { .. } | Mode::SoundEnd { .. } | Mode::SoundStart { .. } => {
                let over = self.row_at(rows, area, p.y).map(|r| r.id).filter(|id| scene.layers.contains_key(*id));
                self.drag_sound(scene, &self.mode, edge, frame, over)
            }
            Mode::Resize { block: id } => {
                let block = scene.blocks.get(id)?;
                let limit = neighbors(id).iter().map(|b| b.start).filter(|s| *s >= block.end()).min().unwrap_or(i32::MAX);
                let end = (edge - own(id)).min((length - own(id)).max(block.end())).min(limit);
                Some(cmd::resize_block(scene, id, end.saturating_sub(block.start).max(1)))
            }
            Mode::Trim { block: id } => {
                let block = scene.blocks.get(id)?;
                let limit = neighbors(id).iter().map(|b| b.end()).filter(|e| *e <= block.start).max().unwrap_or(0);
                Some(cmd::trim_start(scene, id, (edge - own(id)).min(block.end() - 1).max(limit)))
            }
            Mode::Cel { block: id, start } => {
                let block = scene.blocks.get(id)?;
                Some(cmd::move_cel(scene, id, *start, (edge - own(id)).saturating_sub(block.start)))
            }
            Mode::Blocks { from, copy, held } => {
                let blocks: Vec<(&Id, &Block, &Id)> =
                    self.blocks.iter().filter_map(|id| Some((id, &**scene.blocks.get(id)?, layer_of(scene, id)?))).collect();
                let (first, last) = (blocks.iter().map(|b| b.1.start).min()?, blocks.iter().map(|b| b.1.start + shift(b.2)).max()?);
                // They stay within the scene.
                let by = (frame - from).min(length - 1 - last).max(-first);
                // Blocks from one layer can go to another.
                let one = blocks.iter().all(|b| b.2 == blocks[0].2);
                let moved = |b: &Block, l: &Id, over: Option<&Id>| (b.start + by + over.map_or(0, |o| shift(l) - shift(o))).max(0);
                let over = self.row_at(rows, area, p.y).map(|r| r.id).filter(|id| one && scene.layers.contains_key(*id));
                if *copy || *held && modifiers.command {
                    let copies: Vec<(Block, Id)> =
                        blocks.iter().map(|(_, b, l)| (Block { start: moved(b, l, over), ..Block::clone(b) }, over.unwrap_or(l).clone())).collect();
                    return Some(cmd::paste_blocks(scene, &copies).map(|c| c.0));
                }
                let moves: Vec<_> = blocks.iter().map(|(id, b, l)| ((*id).clone(), moved(b, l, over), over.unwrap_or(l).clone())).collect();
                if moves.iter().zip(&blocks).all(|(m, (_, b, l))| m.1 == b.start && m.2 == **l) {
                    return Some(Ok(Transaction::new("", vec![])));
                }
                Some(cmd::move_blocks(scene, &moves))
            }
            Mode::Keys { from, copy, held } => {
                let by = frame - from;
                let keys: Vec<(Id, i32)> = self.keys.iter().cloned().collect();
                (by != 0).then(|| cmd::move_keys(scene, &keys, by, *copy || *held && modifiers.command))
            }
            Mode::Row { id } => {
                let place = self.place_at(rows, names, p.y, id)?;
                Some(cmd::move_row(scene, id, &place))
            }
        }
    }

    /// Where a row goes when it is dropped at a height.
    fn place_at(&self, rows: &[Row], names: Rect, y: f32, moved: &Id) -> Option<Place> {
        let i = if y < names.top() { Some(0) } else { self.index_at(rows, names, y) };
        let Some((i, row)) = i.and_then(|i| Some((i, rows.get(i)?))) else {
            // Below everything, in the outermost group.
            return rows.iter().rev().find(|r| r.depth == 0 && r.nodes.is_empty() && r.id != moved).map(|r| Place::Below(r.id.clone()));
        };
        if !row.nodes.is_empty() {
            // Below the layer it belongs to, or below the last row before it.
            let above = rows[..i].iter().rev().filter(|r| r.nodes.is_empty());
            return above.into_iter().find(|r| r.depth <= row.depth && r.id != moved).map(|r| Place::Below(r.id.clone()));
        }
        let part = ((y - self.row_rect(i, names).top()) / ROW).clamp(0.0, 1.0);
        match row.group {
            Some(open) if part > 0.25 && (part < 0.75 || open) => Some(Place::Into(row.id.clone())),
            _ if part < 0.5 => Some(Place::Above(row.id.clone())),
            _ => Some(Place::Below(row.id.clone())),
        }
    }

    /// Starts something, or handles a click.
    #[expect(clippy::too_many_arguments)]
    fn start(
        &mut self,
        ui: &Ui,
        scene: &Scene,
        rows: &[Row],
        area: Rect,
        response: &egui::Response,
        pointer: Pos2,
        origin: Option<Pos2>,
        hit: Option<&Hit>,
        modifiers: Modifiers,
        player: &mut Player,
        actions: &mut Vec<Action>,
    ) {
        let started = response.drag_started_by(PointerButton::Primary);
        let from = if started { origin.unwrap_or(pointer) } else { pointer };
        let now = if started { self.hit(scene, rows, area, from) } else { hit.cloned() };
        if response.hovered() && matches!(now, Some(Hit::End(_) | Hit::Start(_) | Hit::Cel { .. } | Hit::SoundEnd(_) | Hit::SoundStart(_))) {
            ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        let menu = response.secondary_clicked();
        if !started && !response.clicked() && !menu {
            return;
        }
        let on = self.row_at(rows, area, from.y);
        let row = on.map(|r| r.id.clone());
        let node = on.and_then(|r| if let Some(Hit::Key { node, .. }) = &now { Some(node) } else { r.node_at(self.frame_at(from.x, area)) }).filter(|_| on.is_some_and(|r| !r.nodes.is_empty()));
        if menu {
            self.menu_node = node.cloned();
            self.menu = (self.frame_at(from.x, area).max(0), row.clone());
        }
        if started && modifiers.shift {
            self.mode = Mode::Box { from: from - area.min + self.scroll };
            return;
        }
        match (on, node) {
            (Some(row), Some(node)) => actions.push(row.select(scene, node)),
            (Some(row), None) => actions.push(Action::Select(row.id.clone())),
            _ => {}
        }
        let more = modifiers.shift;
        if !matches!(now, Some(Hit::Sound(_) | Hit::SoundEnd(_) | Hit::SoundStart(_))) {
            self.sounds.ids.clear();
        }
        match &now {
            Some(Hit::Sound(id) | Hit::SoundEnd(id) | Hit::SoundStart(id)) => {
                let selected = self.sounds.ids.contains(id);
                self.blocks.clear();
                self.keys.clear();
                if more && selected {
                    self.sounds.ids.remove(id);
                } else if !selected || !started && !menu {
                    if !more {
                        self.sounds.ids.clear();
                    }
                    self.sounds.ids.insert(id.clone());
                }
                self.chosen = Chosen::Sounds;
                if started {
                    self.mode = match &now {
                        Some(Hit::SoundEnd(id)) => Mode::SoundEnd { id: id.clone() },
                        Some(Hit::SoundStart(id)) => Mode::SoundStart { id: id.clone() },
                        _ => Mode::Sounds { from: self.frame_at(from.x, area) },
                    };
                }
            }
            Some(Hit::Key { node, local, frame }) => {
                let key = (node.clone(), *local);
                if more && self.keys.contains(&key) {
                    self.keys.remove(&key);
                } else if !self.keys.contains(&key) || !started && !menu {
                    if !more {
                        self.keys.clear();
                    }
                    self.keys.insert(key);
                }
                self.blocks.clear();
                self.chosen = Chosen::Keys;
                if started {
                    self.mode = Mode::Keys { from: *frame, copy: false, held: true };
                } else if !menu {
                    // Its values can be changed right away.
                    player.seek(*frame);
                }
            }
            Some(Hit::Block(id) | Hit::End(id) | Hit::Start(id) | Hit::Cel { block: id, .. }) => {
                if more && self.blocks.contains(id) {
                    self.blocks.remove(id);
                } else if !self.blocks.contains(id) || !started && !menu {
                    if !more {
                        self.blocks.clear();
                    }
                    self.blocks.insert(id.clone());
                }
                self.keys.clear();
                self.chosen = Chosen::Blocks;
                if started {
                    self.mode = match &now {
                        Some(Hit::End(id)) => Mode::Resize { block: id.clone() },
                        Some(Hit::Start(id)) => Mode::Trim { block: id.clone() },
                        Some(Hit::Cel { block, start }) => Mode::Cel { block: block.clone(), start: *start },
                        _ => Mode::Blocks { from: self.frame_at(from.x, area), copy: false, held: true },
                    };
                }
            }
            None => {
                self.select_blocks([]);
                if menu && node.is_none() {
                    self.adding = Some(Adding { search: Search::beside_menu(from), frame: Some(self.menu.0), what: List::New });
                }
                if started {
                    self.mode = Mode::Box { from: from - area.min + self.scroll };
                }
            }
        }
    }

    /// Selects blocks that are inside from left to right, or else the keyframes.
    fn box_select(&mut self, scene: &Scene, rows: &[Row], area: Rect, picked: Rect, more: bool) {
        let (mut blocks, mut keys) = (vec![], vec![]);
        for (i, row) in rows.iter().enumerate() {
            let rect = self.row_rect(i, area);
            if rect.bottom() <= picked.top() || rect.top() >= picked.bottom() {
                continue;
            }
            let inside = |frame: i32| picked.x_range().contains(self.x(frame, area) + self.width / 2.0);
            if !row.nodes.is_empty() {
                keys.extend(row.keys(scene).into_iter().filter(|k| !k.3 && inside(k.1)).map(|k| (k.0.clone(), k.2)));
                continue;
            }
            let area = self.shifted(row, area);
            let inside = |frame: i32| picked.x_range().contains(self.x(frame, area) + self.width / 2.0);
            for id in scene.layers.get(row.id).into_iter().flat_map(|l| &l.blocks) {
                let Some(block) = scene.blocks.get(id) else { continue };
                if self.x(block.start, area) >= picked.left() && self.x(block.end(), area) <= picked.right() {
                    blocks.push(id.clone());
                }
                let shown = key_frames(scene, block).into_iter().filter(|k| !k.2);
                keys.extend(shown.filter(|k| inside(k.0)).map(|k| (block.places.clone(), k.1)));
            }
        }
        if !more {
            self.blocks.clear();
            self.keys.clear();
        }
        if blocks.is_empty() && (self.blocks.is_empty() || !keys.is_empty()) {
            self.blocks.clear();
            self.keys.extend(keys);
            self.chosen = if self.keys.is_empty() { Chosen::Nothing } else { Chosen::Keys };
        } else {
            self.keys.clear();
            self.blocks.extend(blocks);
            self.chosen = Chosen::Blocks;
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn run(&mut self, ui: &Ui, command: Command, look: Look, player: &Player, pointer: Pos2, area: Rect, actions: &mut Vec<Action>) {
        let scene = look.scene;
        let text = |e: cmd::Refused| e.to_string();
        let blocks: Vec<Id> = self.blocks.iter().cloned().collect();
        let keys: Vec<(Id, i32)> = self.keys.iter().cloned().collect();
        let mut say = |text: &str| actions.push(Action::Say(text.into()));
        match command {
            Command::Add => self.adding = Some(Adding { search: Search::new(pointer), frame: None, what: List::New }),
            Command::Place => self.place(pointer),
            Command::All => {
                // What is inside of drawings isn't, since it goes with those.
                let layers = scene.layers.iter().filter(|(id, _)| scene.group_around(id).is_none());
                self.select_blocks(layers.flat_map(|(_, l)| &l.blocks).cloned());
            }
            Command::Rename => match look.selected.and_then(|id| Some((id, row_name(scene, id)?))) {
                Some((id, name)) => self.renaming = Some((id.clone(), name.to_string(), true)),
                None => say("Select a layer or a group first"),
            },
            Command::Delete => match (self.chosen, look.selected) {
                (Chosen::Keys, _) if !keys.is_empty() => actions.push(Action::Change(cmd::remove_keys(scene, &keys, None).map_err(text))),
                (Chosen::Blocks, _) if !blocks.is_empty() => actions.push(Action::Change(cmd::remove_blocks(scene, &blocks).map_err(text))),
                (Chosen::Sounds, _) if !self.sounds.ids.is_empty() => {
                    let ids: Vec<Id> = self.sounds.ids.iter().cloned().collect();
                    actions.push(Action::Change(cmd::remove_sounds(scene, &ids).map_err(text)));
                }
                (Chosen::Row, Some(id)) => {
                    // Whatever fed an effect goes on without it.
                    let change = cmd::remove_items(scene, std::slice::from_ref(id), true);
                    actions.push(Action::Change(change.map(|t| Transaction { label: "Delete layer".into(), ..t }).map_err(text)));
                }
                _ => say("Select a block or a keyframe to delete, or click the name of a layer"),
            },
            Command::Copy | Command::Cut => {
                if !keys.is_empty() {
                    (self.copied, self.copied_keys) = (vec![], Copied::new(look, &self.keys));
                    ui.copy_text("Taffy keyframes".into());
                    if command == Command::Cut {
                        actions.push(Action::Change(cmd::remove_keys(scene, &keys, None).map(|t| Transaction { label: "Cut keyframes".into(), ..t }).map_err(text)));
                    }
                    return;
                }
                if blocks.is_empty() {
                    return say("Select blocks or keyframes to copy first");
                }
                self.copied_keys = Copied::default();
                let copied = blocks.iter().filter_map(|id| Some((Block::clone(scene.blocks.get(id)?), layer_of(scene, id)?.clone())));
                self.copied = copied.collect();
                // Without any text, the system wouldn't report pasting.
                ui.copy_text("Taffy blocks".into());
                if command == Command::Cut {
                    actions.push(Action::Change(cmd::remove_blocks(scene, &blocks).map_err(text)));
                }
            }
            Command::Paste if !self.copied_keys.keys.is_empty() => {
                let change = self.copied_keys.paste(look, player.frame());
                actions.push(Action::Change(change.map(|(t, keys)| {
                    self.select_blocks([]);
                    (self.keys, self.chosen) = (keys, Chosen::Keys);
                    t
                })));
            }
            Command::Paste => {
                let Some(first) = self.copied.iter().map(|c| c.0.start).min() else { return say("Copy some blocks or keyframes first") };
                let one = self.copied.iter().all(|c| c.1 == self.copied[0].1);
                let onto = look.selected.filter(|id| one && scene.layers.contains_key(*id));
                let start = |b: &Block, on: &Id| (b.start - first).saturating_add(scene.frame_on(on, player.frame()));
                let new: Vec<(Block, Id)> =
                    self.copied.iter().map(|(b, l)| (b, onto.unwrap_or(l))).map(|(b, on)| (Block { start: start(b, on), ..b.clone() }, on.clone())).collect();
                let change = cmd::paste_blocks(scene, &new).map_err(text);
                actions.push(Action::Change(change.map(|(t, ids)| {
                    self.select_blocks(ids);
                    t
                })));
            }
            Command::Duplicate => {
                let from = self.frame_at(pointer.x, area);
                match self.chosen {
                    Chosen::Keys if !keys.is_empty() => self.mode = Mode::Keys { from, copy: true, held: false },
                    Chosen::Blocks if !blocks.is_empty() => self.mode = Mode::Blocks { from, copy: true, held: false },
                    Chosen::Row if look.selected.is_some() => {
                        let id = look.selected.expect("just checked").clone();
                        let change = cmd::duplicate(scene, &[id]);
                        if let Ok((_, new)) = &change {
                            actions.push(Action::Change(change.as_ref().map(|c| c.0.clone()).map_err(|e| e.to_string())));
                            actions.push(Action::Select(new[0].clone()));
                        }
                    }
                    _ => say("Select blocks or keyframes to duplicate first"),
                }
            }
        }
    }

    fn track_menu(&mut self, ui: &mut Ui, look: Look, commands: &mut Vec<Command>, actions: &mut Vec<Action>) {
        let scene = look.scene;
        let (frame, row) = self.menu.clone();
        ui.set_min_width(200.0);
        let mut change = None;
        let entry = |ui: &mut Ui, enabled: bool, name: &str, keys: &str| {
            let clicked = ui.add_enabled(enabled, egui::Button::new(name).shortcut_text(keys)).clicked();
            if clicked {
                ui.close();
            }
            clicked
        };
        let blocks: Vec<Id> = self.blocks.iter().cloned().collect();
        let keys: Vec<(Id, i32)> = self.keys.iter().cloned().collect();
        self.sound_menu(ui, scene, actions);
        let marked = |(node, frame): &(Id, i32)| scene.nodes.get(node).is_some_and(|n| n.keys.iter().all(|(name, keys)| scene.is_marked(n, name) || !keys.iter().any(|k| k.frame == *frame)));
        if !keys.iter().all(marked) {
            ui.weak(if keys.len() > 1 { "Keyframe types" } else { "Keyframe type" });
            let types: BTreeSet<Ease> = keys.iter().filter_map(|(node, frame)| ease_at(scene, node, *frame)).collect();
            if let Some(ease) = ease_menu(ui, types.first().copied().filter(|_| types.len() == 1), &Ease::ALL) {
                change = Some(cmd::set_ease(scene, &keys, None, ease).map_err(|e| e.to_string()));
            }
            ui.separator();
        }
        let node = self.menu_node.clone();
        let effect = match (&row, &node) {
            (Some(layer), Some(node)) if scene.layers.contains_key(layer) => scene.effect_inside(layer, node, frame),
            (_, Some(id)) | (Some(id), None) => scene.effect_at(id, frame),
            _ => None,
        };
        if let Some(effect) = effect {
            change = change.or(marker_menu(ui, look, effect, frame));
        }
        if let Some(effect) = effect.filter(|e| look.registry.numbers(e).iter().any(|n| !scene.is_marked(e.node, &n.0)) || !look.registry.lists(e).is_empty()) {
            ui.menu_button(format!("Add keyframe on frame {}", frame + 1), |ui| {
                let values = look.registry.numbers(&effect);
                for (name, list) in look.registry.lists(&effect) {
                    let kind = look.registry.get(&effect.node.kind, effect.node.kind_version);
                    let label = kind.and_then(|k| k.settings().iter().find(|s| s.name == name)).map_or(name, |s| s.label);
                    if entry(ui, true, label, "") {
                        change = Some(cmd::add_list_key(scene, effect.id, name, &list, effect.frame).map_err(|e| e.to_string()));
                    }
                }
                for (name, label, _) in &values {
                    if let Some(label) = label
                        && entry(ui, true, label, "")
                    {
                        change = Some(insert_keys(scene, look.registry, Some(effect), Some(name)));
                    }
                }
                if values.len() > 1 {
                    ui.separator();
                    if entry(ui, true, "All of them", "") {
                        let all: Vec<(&str, f32)> = values.iter().map(|v| (&*v.0, v.2)).collect();
                        change = Some(cmd::add_keys(scene, effect.id, &all, effect.frame).map_err(|e| e.to_string()));
                    }
                }
            });
            ui.separator();
        }
        if let [id] = &blocks[..]
            && let Some(block) = scene.blocks.get(id)
        {
            let mut looping = block.looping;
            if ui.checkbox(&mut looping, "Loop").on_hover_text("Repeat the content when the block is made longer").clicked() {
                change = Some(cmd::set_looping(scene, id, looping).map_err(|e| e.to_string()));
                ui.close();
            }
            if let Some(mut always) = cmd::always_active(scene, &block.places)
                && ui.checkbox(&mut always, "Always active").on_hover_text("Works on frames without a block too").clicked()
            {
                change = Some(cmd::set_always_active(scene, &block.places, always).map_err(|e| e.to_string()));
                ui.close();
            }
            let shared = scene.blocks.values().filter(|b| b.places == block.places).count() > 1;
            if ui.add_enabled(shared, egui::Button::new("Make unique")).on_hover_text("Stop sharing drawings or settings with copies of this block").clicked() {
                change = Some(cmd::make_unique(scene, id).map_err(|e| e.to_string()));
                ui.close();
            }
            if !block.cels.is_empty() && scene.timed_by(&block.places).is_none() && entry(ui, true, "Remove this drawing", "") {
                let layer = layer_of(scene, id).cloned().unwrap_or(Id::root());
                change = Some(cmd::remove_cel(scene, &layer, frame).map_err(|e| e.to_string()));
            }
            ui.separator();
        }
        // The node that was clicked, or else everything on the row.
        let block = row.as_ref().and_then(|layer| scene.active_block(layer, frame)).map(|a| a.block.places.clone());
        if let Some(from) = node.or(block).or(row.clone()) {
            self.connect_button(ui, look, &from, frame);
            ui.separator();
        }
        let any = !blocks.is_empty() || !keys.is_empty();
        let sounds = !self.sounds.ids.is_empty();
        new_rows(ui, row.as_ref(), scene, actions);
        ui.menu_button("Import", |ui| {
            let mut refers = look.refers;
            if let Some(what) = crate::imports::menu(ui, &mut refers) {
                let layer = row.clone().filter(|id| scene.layers.contains_key(id));
                actions.push(Action::Import { what, layer, frame });
            }
            if refers != look.refers {
                actions.push(Action::Refer(refers));
            }
        });
        for (enabled, name, keys, command) in [
            (true, "Add...", "Shift+A", Command::Add),
            (true, "Place a node...", "Shift+P", Command::Place),
            (any, "Duplicate", "Shift+D", Command::Duplicate),
            (any, "Cut", "Ctrl+X", Command::Cut),
            (any, "Copy", "Ctrl+C", Command::Copy),
            (!self.copied.is_empty() || !self.copied_keys.keys.is_empty(), "Paste on the current frame", "Ctrl+V", Command::Paste),
            (any || sounds, "Delete", "X", Command::Delete),
        ] {
            if entry(ui, enabled, name, keys) {
                commands.push(command);
            }
        }
        ui.separator();
        ui.menu_button("Show", |ui| self.shows.menu(ui));
        actions.extend(change.map(Action::Change));
    }

    /// Lists the nodes that are there, to put a block with one on the timeline.
    pub fn place(&mut self, at: Pos2) {
        self.adding = Some(Adding { search: Search::existing(at), frame: None, what: List::Existing });
    }

    /// The list of things to add to the timeline.
    fn add_menu(&mut self, ui: &Ui, look: Look, frame: i32, actions: &mut Vec<Action>) {
        let Some(adding) = &mut self.adding else { return };
        let frame = adding.frame.unwrap_or(frame);
        match adding.what.clone() {
            List::New => {}
            List::Existing => return self.place_menu(ui, look, look.drawn_at(frame), actions),
            List::Targets(from) => return self.connect_menu(ui, look, &from, look.at(&from, frame), actions),
        }
        let search = &mut adding.search;
        // Everything that the graph can add, too. A bitmap is among the media.
        let nodes = look.registry.newest_types().filter(|t| t.id() != cmd::BITMAP);
        let mut choices: Vec<(Entry, New)> = vec![(Entry::new("Presets", "Drawing"), New::Drawing)];
        let presets = look.scene.presets.iter().filter(|(id, _)| **id != Preset::drawing_id());
        choices.extend(presets.map(|(id, p)| (Entry::new("Presets", &p.name), New::Preset(id.clone()))));
        choices.push((Entry::new("Layers", "Layer"), New::Layer));
        choices.push((Entry::new("Layers", "Group"), New::Group));
        choices.push((Entry::new("Media", BITMAP), New::Bitmap));
        choices.push((Entry::new("Sound", "Sound file..."), New::Sound));
        choices.extend(nodes.map(|t| (Entry::of(t), New::Node(new_node(t, look.page, frame)))));
        let names: Vec<Entry> = choices.iter().map(|c| c.0.clone()).collect();
        match search.show(ui, &names) {
            Answer::Waiting => {}
            Answer::Closed { click } => (self.adding, self.ignore) = (None, click),
            Answer::Picked(i) => {
                self.adding = None;
                self.add(look, choices.swap_remove(i).1, frame, actions);
            }
        }
    }

    /// Adds something at a frame, on the selected layer or a new one.
    fn add(&mut self, look: Look, new: New, frame: i32, actions: &mut Vec<Action>) {
        let scene = look.scene;
        let (parent, place) = above(scene, look.within.or(look.selected));
        let layer = look.selected.filter(|id| look.within.is_none() && scene.layers.contains_key(*id));
        // A drawing goes where it shows, and what comes after it is on the frame itself.
        let drawn = match &new {
            New::Node(node) => look.registry.get(&node.kind, node.kind_version).is_some_and(|k| k.in_drawing() || k.asks_files()) || crate::graph::times(look.registry, node),
            New::Drawing | New::Preset(_) | New::Bitmap => true,
            New::Layer | New::Group | New::Sound => false,
        };
        let frame = if drawn { look.drawn_at(frame) } else { frame };
        let added = match new {
            New::Node(node) => {
                let Some(kind) = look.registry.get(&node.kind, node.kind_version) else { return };
                let drawn = look.within.map(|g| scene.whole(g)).or_else(|| layer.and_then(|id| scene.active_block(id, frame)).map(|a| &a.block.places));
                let drawn = drawn.filter(|p| scene.groups.contains_key(*p) && scene.drawing_of(p).is_some());
                let times = crate::graph::times(look.registry, &node);
                if kind.in_drawing() || times {
                    let part = kind.in_drawing();
                    // Without a drawing on this frame, the layer can still get one.
                    let own = crate::graph::stands_alone(kind);
                    let free = layer.filter(|l| drawn.is_none() && cmd::layer_holds(scene, l) != Some(Holds::Effects) && scene.active_block(l, frame).is_none());
                    if let Some(group) = look.within.or(drawn).filter(|_| part && drawn.is_some()) {
                        return match cmd::add_part(scene, group, node) {
                            Ok((t, node)) => {
                                actions.push(Action::Change(Ok(t)));
                                actions.push(Action::Inside { layer: scene.placed_with(group).and_then(|p| scene.layer_of(p)).cloned(), node });
                            }
                            Err(e) => actions.push(Action::Change(Err(e.to_string()))),
                        };
                    }
                    // A Brush that is on a layer by itself.
                    let alone = layer.filter(|l| scene.placed_on(l).iter().any(|p| scene.nodes.get(*p).is_some_and(|n| crate::graph::times_others(look.registry, n))));
                    let timed = alone.and_then(|l| crate::graph::shown(scene, l, frame)).or(drawn).filter(|p| times && scene.timed_by(p).is_none());
                    // It gets frames of its own.
                    let by_itself = || {
                        if let Some(empty) = layer.filter(|l| scene.layers[*l].blocks.is_empty()) {
                            let (t, id) = cmd::draw_on_layer(scene, empty, frame, node.clone())?;
                            return Ok((t, Some(empty.clone()), id));
                        }
                        let (t, [id, node]) = cmd::add_drawn_node(scene, &parent, &layer_name(scene), frame, node.clone())?;
                        Ok((placed(scene, (t, id.clone()), place.clone())?.0, Some(id), node))
                    };
                    let made = match (timed, free) {
                        (Some(place), _) => cmd::add_timing(scene, place, node).map(|(t, node)| (t, layer.filter(|_| alone.is_none()).cloned(), node)),
                        _ if alone.is_some() && part && !crate::graph::times_others(look.registry, &node) => {
                            cmd::add_follower(scene, alone.expect("there is one"), node).map(|(t, node)| (t, None, node))
                        }
                        _ if own => by_itself(),
                        (None, Some(layer)) if alone.is_none() => drawing_here(scene, layer, frame, &node, times),
                        _ => cmd::add_drawing_with(scene, &parent, &layer_name(scene), frame, node)
                            .and_then(|(t, [id, node])| Ok((placed(scene, (t, id.clone()), place)?.0, Some(id), node))),
                    };
                    match made {
                        Ok((t, layer, node)) => {
                            self.closed.remove(&parent);
                            actions.push(Action::Change(Ok(t)));
                            actions.push(Action::Inside { layer, node });
                        }
                        Err(e) => actions.push(Action::Change(Err(e.to_string()))),
                    }
                    return;
                }
                // These are nothing without files.
                if kind.asks_files() {
                    let kind = if node.kind == "core.video" { MediaKind::Video } else { MediaKind::Series };
                    return actions.push(Action::Import { what: Choice::Media { kind, folder: false }, layer: look.selected.cloned(), frame });
                }
                // What gives values, or puts pictures together, works on every frame.
                if matches!(kind.role(), Role::Value | Role::Composite) {
                    match cmd::add_graph_node(scene, &parent, node, None) {
                        Ok((t, node)) => {
                            actions.push(Action::Change(Ok(t)));
                            actions.push(Action::Inside { layer: None, node });
                            actions.push(Action::Say(format!("Added a {} node. It has no block, since it works on every frame. Connect it in the graph", kind.label())));
                        }
                        Err(e) => actions.push(Action::Change(Err(e.to_string()))),
                    }
                    return;
                }
                // On the selected layer, unless that is for drawings.
                match layer.filter(|id| cmd::layer_holds(scene, id) != Some(Holds::Drawings)) {
                    Some(layer) => cmd::add_effect(scene, layer, node, frame).map(|(t, _)| (t, layer.clone())),
                    None => {
                        let new = cmd::add_layer(scene, &parent, &free_name(scene, &kind.label().to_lowercase())).and_then(|new| placed(scene, new, place));
                        new.and_then(|(t, id)| Ok((t.then(scene, |s| Ok(cmd::add_effect(s, &id, node, frame)?.0))?, id)))
                    }
                }
            }
            New::Preset(id) => cmd::add_preset(scene, &parent, &id, &crate::graph::preset_name(scene, &id), frame).and_then(|new| placed(scene, new, place)),
            New::Sound => return actions.push(Action::Import { what: Choice::Sound, layer: layer.cloned(), frame }),
            New::Bitmap => {
                let what = Choice::Media { kind: MediaKind::Picture, folder: false };
                return actions.push(Action::Import { what, layer: look.selected.cloned(), frame });
            }
            New::Drawing => {
                // On the selected layer, if there is room.
                let free = |id: &&Id| cmd::layer_holds(scene, id) != Some(Holds::Effects) && scene.active_block(id, frame).is_none();
                if let Some(layer) = layer.filter(free) {
                    return actions.push(Action::Change(cmd::add_drawing(scene, layer, frame).map(|new| new.0).map_err(|e| e.to_string())));
                }
                cmd::add_drawing_layer(scene, &parent, &layer_name(scene), frame).and_then(|new| placed(scene, new, place))
            }
            New::Layer => cmd::add_layer(scene, &parent, &layer_name(scene)).and_then(|new| placed(scene, new, place)),
            New::Group => cmd::add_group(scene, &parent, &free_name(scene, "group")).and_then(|new| placed(scene, new, place)),
        };
        match added {
            Ok((t, id)) => {
                self.closed.remove(&parent);
                actions.push(Action::Change(Ok(t)));
                actions.push(Action::Select(id));
            }
            Err(e) => actions.push(Action::Change(Err(e.to_string()))),
        }
    }

    /// Takes something that was dragged here from another panel. It goes above the
    /// row that it is dropped on.
    fn take_dropped(&mut self, ui: &Ui, look: Look, rows: &[Row], tracks: Rect, names: Rect, actions: &mut Vec<Action>) {
        if let Some(new) = self.wanted.take().and_then(|item| New::of(&item, look, self.frame)) {
            self.add(look, new, self.frame, actions);
        }
        let over = ui.input(|i| i.pointer.latest_pos()).filter(|p| (tracks.contains(*p) || names.contains(*p)) && ui.rect_contains_pointer(tracks.union(names)));
        let Some(p) = over.filter(|_| egui::DragAndDrop::has_payload_of_type::<Item>(ui.ctx())) else { return };
        let row = self.row_at(rows, tracks, p.y).map(|r| r.id);
        // In front of the names, the current frame counts.
        let frame = if tracks.contains(p) { self.frame_at(p.x, tracks).max(0) } else { self.frame };
        let line = Stroke::new(2.0, theme::ACCENT);
        ui.painter().rect_stroke(tracks.union(names), 0.0, line, StrokeKind::Inside);
        if tracks.contains(p) {
            ui.painter_at(tracks).vline(self.x(frame, tracks), tracks.y_range(), line);
        }
        if ui.input(|i| i.pointer.any_released())
            && let Some(item) = egui::DragAndDrop::take_payload::<Item>(ui.ctx())
        {
            let Some(new) = New::of(&item, look, frame) else { return };
            self.add(Look { selected: row.or(look.selected), ..look }, new, frame, actions);
        }
    }

    /// The same for nodes that exist, in the group that is selected or that has
    /// the selected layer.
    fn place_menu(&mut self, ui: &Ui, look: Look, frame: i32, actions: &mut Vec<Action>) {
        let (parent, _) = above(look.scene, look.selected);
        let all = placeable(look, &parent);
        let names: Vec<Entry> = all.iter().map(|(entry, _)| entry.clone()).collect();
        let Some(adding) = &mut self.adding else { return };
        match adding.search.show(ui, &names) {
            Answer::Waiting => {}
            Answer::Closed { click } => (self.adding, self.ignore) = (None, click),
            Answer::Picked(i) => {
                self.adding = None;
                let (entry, item) = &all[i];
                let name = free_name(look.scene, &entry.name.to_lowercase());
                match cmd::place(look.scene, item, look.selected, &name, frame, PLACED) {
                    Ok((t, layer)) => {
                        self.closed.remove(&parent);
                        actions.push(Action::Change(Ok(t)));
                        actions.push(Action::Select(layer));
                    }
                    Err(e) => actions.push(Action::Change(Err(e.to_string()))),
                }
            }
        }
    }

    /// The button that lists what something can be connected to.
    fn connect_button(&mut self, ui: &mut Ui, look: Look, from: &Id, frame: i32) {
        let any = !targets(look.scene, look.registry, from, frame).is_empty();
        let button = ui.add_enabled(any, egui::Button::new("Connect to..."));
        if button.on_disabled_hover_text("Nothing here takes what this gives").clicked() {
            let at = ui.input(|i| i.pointer.latest_pos()).unwrap_or(ui.min_rect().min);
            self.adding = Some(Adding { search: Search::connecting(at), frame: None, what: List::Targets(from.clone()) });
            ui.close();
        }
    }

    /// Lists what something can be connected to.
    fn connect_menu(&mut self, ui: &Ui, look: Look, from: &Id, frame: i32, actions: &mut Vec<Action>) {
        let all = targets(look.scene, look.registry, from, frame);
        let names: Vec<Entry> = all.iter().map(|t| t.entry.clone()).collect();
        let Some(adding) = &mut self.adding else { return };
        match adding.search.show(ui, &names) {
            Answer::Waiting => {}
            Answer::Closed { click } => (self.adding, self.ignore) = (None, click),
            Answer::Picked(i) => {
                self.adding = None;
                actions.push(Action::Change(connect_to(look.scene, from, &all[i])));
            }
        }
    }

    fn x(&self, frame: i32, tracks: Rect) -> f32 {
        tracks.left() - self.scroll.x + frame as f32 * self.width
    }
    fn frame_at(&self, x: f32, tracks: Rect) -> i32 {
        ((x - tracks.left() + self.scroll.x) / self.width).floor() as i32
    }

    fn navigate(&mut self, ui: &Ui, rect: Rect, tracks: Rect, player: &Player) {
        if std::mem::take(&mut self.fit) {
            self.width = ((tracks.width() - 12.0) / player.length() as f32).clamp(3.0, 24.0);
            self.scroll = Vec2::ZERO;
        }
        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p) && ui.rect_contains_pointer(rect));
        if let Some(pointer) = pointer {
            let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta()));
            if zoom != 1.0 {
                let from_left = (pointer.x - tracks.left()).max(0.0);
                let frame = (from_left + self.scroll.x) / self.width;
                self.width = (self.width * zoom).clamp(*WIDTHS.start(), *WIDTHS.end());
                self.scroll.x = frame * self.width - from_left;
            }
            self.scroll -= scroll;
        }
        if player.frame() != self.frame {
            // Turn the page when the playhead leaves the view.
            let x = player.frame() as f32 * self.width;
            if x < self.scroll.x || x + self.width > self.scroll.x + tracks.width() {
                self.scroll.x = x;
            }
            self.frame = player.frame();
        }
        let content = vec2(player.length() as f32 * self.width + 12.0, self.tops.last().copied().unwrap_or(0.0) + 4.0);
        self.scroll = self.scroll.min(content - tracks.size()).max(Vec2::ZERO);
    }

    fn row_rect(&self, index: usize, area: Rect) -> Rect {
        let top = area.top() - self.scroll.y + self.tops.get(index).copied().unwrap_or(index as f32 * ROW);
        Rect::from_min_max(pos2(area.left(), top), pos2(area.right(), top + ROW))
    }

    /// The part of an area where a row can be seen. The ones inside of a drawing are
    /// uncovered as the rows below make room.
    fn visible(&self, index: usize, area: Rect) -> Rect {
        let end = self.ends.get(index).map_or(area.bottom(), |end| area.top() - self.scroll.y + end);
        Rect::from_min_max(area.min, pos2(area.right(), area.bottom().min(end)))
    }

    /// Works out where each row is. The next drawing on a layer can have more rows inside
    /// of it, or fewer. Then those below go to their new places, if there is a `ctx`.
    fn lay_out(&mut self, rows: &[Row], ctx: Option<&egui::Context>) {
        (self.tops, self.ends) = (vec![], vec![]);
        let mut y = 0.0;
        let mut i = 0;
        while let Some(row) = rows.get(i) {
            self.tops.push(y);
            self.ends.push(y + ROW);
            y += ROW;
            i += 1;
            if row.opens.is_none() || row.region.is_some() {
                continue;
            }
            let inside = rows[i..].iter().take_while(|r| r.region == Some(row.id)).count();
            let wanted = inside.max(row.reserve) as f32 * ROW;
            let id = egui::Id::unique(("rows inside", row.id.as_str()));
            let height = ctx.map_or(wanted, |ctx| ctx.animate_value_with_time(id, wanted, MOVING));
            for k in 0..inside {
                self.tops.push(y + k as f32 * ROW);
                self.ends.push(y + height);
            }
            y += height;
            i += inside;
        }
        self.tops.push(y);
    }

    #[expect(clippy::too_many_arguments)]
    fn paint_tracks(
        &self,
        painter: &Painter,
        area: Rect,
        frames: Range<i32>,
        look: Look,
        rows: &[Row],
        player: &Player,
        ui: &Ui,
    ) {
        let scene = look.scene;
        let visuals = ui.visuals();
        let line = visuals.widgets.noninteractive.bg_stroke;
        painter.rect_filled(area, 0.0, visuals.extreme_bg_color);
        // Past the end of the scene.
        let end = self.x(player.length(), area).max(area.left());
        painter.rect_filled(Rect::from_min_max(pos2(end, area.top()), area.max), 0.0, visuals.panel_fill);

        for (i, row) in rows.iter().enumerate() {
            let rect = self.row_rect(i, area);
            let clip = self.visible(i, area);
            if !rect.intersects(clip) || !clip.is_positive() {
                continue;
            }
            let painter = &painter.with_clip_rect(clip);
            if row.group.is_some() {
                painter.rect_filled(rect, 0.0, visuals.faint_bg_color);
            }
            if look.selected == Some(row.id) {
                painter.rect_filled(rect, 0.0, SELECTED.gamma_multiply(0.25));
            }
            painter.hline(rect.x_range(), rect.bottom(), Stroke::new(line.width, line.color.gamma_multiply(0.5)));
            if !row.nodes.is_empty() {
                self.paint_key_row(painter, area, rect, look, row);
                continue;
            }
            let area = self.shifted(row, area);
            let frames = frames.start.saturating_sub(row.shift)..frames.end.saturating_sub(row.shift);
            if cmd::always_active(scene, row.id) == Some(true) {
                // It works on the other frames too.
                let across = self.x(0, area)..=self.x(if row.span.is_some() { scene.length_on(row.id) } else { player.length() }, area);
                painter.rect_filled(Rect::from_x_y_ranges(across, rect.center().y - 2.0..=rect.center().y + 2.0), 1.0, NODE.gamma_multiply(0.45));
            }
            let blocks = scene.layers.get(row.id).into_iter().flat_map(|l| &l.blocks).filter_map(|id| Some((id, scene.blocks.get(id)?)));
            let room = self.block_row(scene, row.id, rect);
            for (id, block) in blocks.filter(|(_, b)| b.start < frames.end && b.end() > frames.start) {
                self.paint_block(painter, area, room, frames.clone(), look, id, block);
            }
            self.paint_sounds(painter, area, rect, look, row.id);
            // Nothing shows where the drawing around it doesn't.
            if let Some((from, to)) = row.span {
                let shade = visuals.panel_fill.gamma_multiply(0.75);
                let [from, to] = [from, to].map(|f| self.x(f, clip).clamp(clip.left(), clip.right()));
                for across in [clip.left()..=from, to..=clip.right()] {
                    painter.rect_filled(Rect::from_x_y_ranges(across, rect.y_range()), 0.0, shade);
                }
            }
        }
        let x = self.x(player.frame(), area);
        let now = Rect::from_x_y_ranges(x..=x + self.width, area.y_range());
        painter.rect_filled(now, 0.0, PLAYHEAD.gamma_multiply(0.14));
        painter.vline(x + self.width / 2.0, area.y_range(), Stroke::new(1.5, PLAYHEAD.gamma_multiply(0.85)));
    }

    #[expect(clippy::too_many_arguments)]
    fn paint_block(&self, painter: &Painter, area: Rect, row: Rect, frames: Range<i32>, look: Look, id: &Id, block: &Block) {
        let scene = look.scene;
        let drawing = scene.drawing_of(&block.places).is_some();
        let color = if drawing { DRAWING } else { NODE };
        let rect = Rect::from_x_y_ranges(self.x(block.start, area)..=self.x(block.end(), area), row.y_range());
        let rect = rect.shrink2(vec2(0.5, 2.5));
        let radius = CornerRadius::same(4);
        painter.rect_filled(rect, radius, theme::BACK.lerp_to_gamma(color, 0.5));
        // Light from above.
        painter.hline(rect.left() + 3.0..=rect.right() - 3.0, rect.top() + 1.0, Stroke::new(1.0, Color32::from_white_alpha(38)));
        // Repeats are darker than the original.
        if block.looping {
            let first = self.x(block.start.saturating_add(block.content_length), area).min(rect.right());
            painter.rect_filled(Rect::from_min_max(pos2(first, rect.top()), rect.max), radius, Color32::from_black_alpha(70));
        }
        let line = if self.blocks.contains(id) { Stroke::new(2.0, CHOSEN) } else { Stroke::new(1.0, theme::BACK.lerp_to_gamma(color, 0.8)) };
        painter.rect_stroke(rect, radius, line, StrokeKind::Inside);

        let mut name_from = rect.left();
        let timed = timed(scene, block);
        if let Some(timed) = &timed {
            for (i, (frame, name, drawn)) in timed.iter().enumerate() {
                let (x, end) = (self.x(*frame, area), timed.get(i + 1).map_or(rect.right(), |n| self.x(n.0, area)));
                if *frame > block.start {
                    painter.vline(x, rect.y_range(), Stroke::new(1.0, color));
                }
                // One that still has to be drawn stands out.
                let color = if *drawn { Color32::WHITE.gamma_multiply(0.9) } else { KEYED };
                let text = painter.layout_no_wrap(name.to_string(), FontId::proportional(11.0), color);
                if text.size().x + 2.0 <= end - x {
                    painter.galley(pos2(x + (end - x).min(self.width * 2.0) / 2.0 - text.size().x / 2.0, rect.center().y - text.size().y / 2.0), text, color);
                }
            }
        }
        if drawing && timed.is_none() {
            for (frame, cel, repeat) in cel_starts(block, frames) {
                let x = self.x(frame, area);
                let strength = if repeat { 0.5 } else { 1.0 };
                if frame > block.start {
                    painter.vline(x, rect.y_range(), Stroke::new(1.0, color.gamma_multiply(strength)));
                }
                // The number at the end of the cel's name.
                let name = scene.cels.get(cel).map_or("?", |c| c.name.as_str());
                let number = name.rsplit('-').next().unwrap_or(name);
                if self.width >= 11.0 {
                    let at = pos2(x + self.width / 2.0, rect.center().y);
                    let text = Color32::WHITE.gamma_multiply(0.9 * strength);
                    painter.text(at, Align2::CENTER_CENTER, number, FontId::proportional(11.0), text);
                }
                if frame == block.start && self.width >= 11.0 {
                    name_from = x + self.width;
                }
            }
        }
        let marked = self.paint_stretches(painter, area, rect, look, &block.places, Some(block), 0);
        // The name, if there is a clear space for it before the next cel.
        let keys = key_frames(scene, block);
        let next = block.cels.iter().map(|(at, _)| *at).filter(|at| *at > 0).chain(keys.iter().map(|k| k.0 - block.start).filter(|at| *at > 0)).min();
        if keys.first().is_some_and(|k| k.0 == block.start) {
            name_from = self.x(block.start, area) + self.width / 2.0 + 4.0;
        }
        let until = next.map_or(rect.right(), |at| self.x(block.start.saturating_add(at), area)).min(rect.right());
        let from = name_from.max(painter.clip_rect().left()) + 5.0;
        let text = painter.layout_no_wrap(block_name(look, block), FontId::proportional(11.0), Color32::from_white_alpha(200));
        if timed.is_none() && !marked && from + text.size().x + 4.0 <= until {
            painter.galley(pos2(from, rect.center().y - text.size().y / 2.0), text, Color32::WHITE);
        }
        self.paint_keys(painter, area, rect.center().y, scene, &block.places, &keys);
    }

    /// The column of names.
    fn names(&mut self, ui: &mut Ui, area: Rect, look: Look, rows: &[Row], commands: &mut Vec<Command>, actions: &mut Vec<Action>) {
        let (all, whole) = (area, ui.painter_at(area));
        whole.rect_filled(area, 0.0, ui.visuals().panel_fill);
        let moving = if let Mode::Row { id } = &self.mode { Some(id.clone()) } else { None };
        for (i, row) in rows.iter().enumerate() {
            let rect = self.row_rect(i, all);
            let area = self.visible(i, all);
            if !rect.intersects(area) || !area.is_positive() {
                continue;
            }
            let painter = whole.with_clip_rect(area);
            if !row.nodes.is_empty() {
                self.key_name(ui, &painter, area, rect, look, row, actions);
                continue;
            }
            let left = rect.left() + 8.0 + row.depth as f32 * 14.0;
            let chosen = look.selected == Some(row.id);
            let sense = ui.interact(rect.intersect(area), ui.scope_id().with(row.id.as_str()), Sense::click_and_drag());
            sense.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, &*row.name));
            let mut color = if row.group.is_some() { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
            if chosen {
                painter.rect_filled(rect, 0.0, SELECTED);
                painter.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, theme::ACCENT);
                color = Color32::WHITE;
            } else if sense.hovered() {
                painter.rect_filled(rect, 0.0, ui.visuals().widgets.hovered.weak_bg_fill);
            }
            if look.bypassed.contains(row.id) || moving.as_ref() == Some(row.id) {
                color = color.gamma_multiply(0.45);
            }
            let on_triangle = sense.interact_pointer_pos().is_some_and(|p| row.group.or(row.opens).is_some() && p.x < left + 14.0);
            if sense.clicked() && on_triangle {
                if row.group.or(row.opens) == Some(true) {
                    self.opened.remove(row.id);
                    self.closed.insert(row.id.clone());
                } else {
                    self.closed.remove(row.id);
                    self.opened.insert(row.id.clone());
                }
            } else if sense.clicked() || sense.secondary_clicked() || sense.drag_started() {
                self.select_blocks([]);
                self.chosen = Chosen::Row;
                actions.push(Action::Select(row.id.clone()));
            }
            if sense.double_clicked() && !on_triangle {
                self.renaming = Some((row.id.clone(), row.name.to_string(), true));
            }
            if sense.drag_started_by(PointerButton::Primary) {
                self.mode = Mode::Row { id: row.id.clone() };
            }
            sense.context_menu(|ui| {
                ui.set_min_width(210.0);
                new_rows(ui, Some(row.id), look.scene, actions);
                if let Some(group) = look.scene.active_block(row.id, look.at(row.id, self.shown)).map(|a| &a.block.places).filter(|p| look.scene.groups.contains_key(*p)) {
                    new_rows(ui, Some(group), look.scene, actions);
                }
                for (name, keys, command) in [
                    ("Add...", "Shift+A", Command::Add),
                    ("Place a node...", "Shift+P", Command::Place),
                    ("Rename", "F2", Command::Rename),
                    ("Duplicate", "Shift+D", Command::Duplicate),
                    ("Delete", "X", Command::Delete),
                ] {
                    if ui.add(egui::Button::new(name).shortcut_text(keys)).clicked() {
                        commands.push(command);
                        ui.close();
                    }
                }
                self.connect_button(ui, look, row.id, self.frame);
                ui.separator();
                tag_row(ui, look.scene, row.id, actions);
                ui.separator();
                let mut onion = cmd::in_onion_skin(look.scene, row.id);
                if ui.checkbox(&mut onion, "Include in onion skin").clicked() {
                    actions.push(Action::Change(cmd::set_onion_skin(look.scene, row.id, onion).map_err(|e| e.to_string())));
                    ui.close();
                }
                let all = parts(look.registry, look.scene, row.id, look.at(row.id, self.shown));
                if !all.is_empty() {
                    ui.menu_button("In this drawing", |ui| {
                        for Part { part, name, node, .. } in all {
                            let mut on = node.is_some();
                            if ui.checkbox(&mut on, name).on_hover_text("What was drawn with a node is gone with it").clicked() {
                                actions.push(match node {
                                    Some(node) => Action::Change(cmd::remove_items(look.scene, &[node], false).map_err(|e| e.to_string())),
                                    None => Action::Part { layer: row.id.clone(), kind: part },
                                });
                                ui.close();
                            }
                        }
                    });
                    let more = ui.menu_button("Add to this drawing", |ui| part_buttons(ui, look.registry)).inner.flatten();
                    if more.is_some() {
                        ui.close();
                    }
                    actions.extend(more.map(|kind| Action::Part { layer: row.id.clone(), kind }));
                }
                ui.separator();
                ui.menu_button("Show", |ui| self.shows.menu(ui));
            });
            let taken = self.onion_button(ui, rect, area, look.scene, row.id, actions);
            if let Some(open) = row.group.or(row.opens) {
                painter.add(triangle(pos2(left + 4.0, rect.center().y), open, color));
            }
            let (icon, tint) = row_icon(look, row.id);
            let faint = if look.bypassed.contains(row.id) { 0.4 } else { 1.0 };
            paint_icon(&painter, pos2(left + 21.0, rect.center().y), 0.6, &icon, if chosen { Color32::WHITE } else { tint.gamma_multiply(faint) });
            let tag = look.scene.tag(row.id);
            if let Some(tag) = tag {
                paint_tag(&painter, rect, tag);
            }
            let taken = if tag.is_some() { TAG + 8.0 } else { taken.max(6.0) };
            let place = Rect::from_min_max(pos2(left + 33.0, rect.top()), pos2(rect.right() - taken, rect.bottom()));
            if self.rename_box(ui, look.scene, row.id, place, area, actions) {
                continue;
            }
            let font = if row.group.is_some() { theme::bold(12.5) } else { FontId::proportional(12.5) };
            let text = egui::RichText::new(&*row.name).font(font).color(color);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(place).layout(egui::Layout::left_to_right(egui::Align::Center)));
            inner.set_clip_rect(area);
            inner.add(egui::Label::new(text).truncate().selectable(false).sense(Sense::empty()));
        }
        let painter = whole;
        // Below the rows there is room to add more.
        let below = Rect::from_min_max(pos2(area.left(), self.row_rect(rows.len(), area).top().max(area.top())), area.max);
        if below.is_positive() {
            let empty = ui.interact(below, ui.scope_id().with("below the rows"), Sense::click());
            empty.context_menu(|ui| {
                ui.set_min_width(210.0);
                new_rows(ui, None, look.scene, actions);
                if ui.add(egui::Button::new("Add...").shortcut_text("Shift+A")).clicked() {
                    commands.push(Command::Add);
                    ui.close();
                }
                ui.separator();
                ui.menu_button("Show", |ui| self.shows.menu(ui));
            });
        }
        // Where the row that is being dragged would go.
        if let (Some(id), Some(p)) = (moving, ui.input(|i| i.pointer.latest_pos()))
            && let Some(place) = self.place_at(rows, area, p.y, &id)
        {
            let (Place::Above(to) | Place::Below(to) | Place::Into(to)) = &place;
            if let Some(i) = rows.iter().position(|r| r.id == to) {
                let rect = self.row_rect(i, area);
                let line = Stroke::new(2.0, CHOSEN);
                // Below an open group's rows, or a closed one.
                let end = rows[i + 1..].iter().take_while(|r| r.depth > rows[i].depth).count();
                match place {
                    Place::Into(_) => drop(painter.rect_stroke(rect.shrink(1.0), 3.0, line, StrokeKind::Inside)),
                    Place::Above(_) => drop(painter.hline(rect.x_range(), rect.top(), line)),
                    Place::Below(_) => drop(painter.hline(rect.x_range(), self.row_rect(i + end, area).bottom(), line)),
                }
            }
        }
    }

    /// Returns whether this row is being renamed.
    fn rename_box(&mut self, ui: &mut Ui, scene: &Scene, id: &Id, place: Rect, area: Rect, actions: &mut Vec<Action>) -> bool {
        let Some((_, text, fresh)) = self.renaming.as_mut().filter(|r| r.0 == *id) else { return false };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(place.shrink2(vec2(0.0, 2.0))).id_salt("rename"));
        child.set_clip_rect(area);
        let mut edit = egui::TextEdit::singleline(text).margin(vec2(4.0, 1.0)).show(&mut child);
        let response = edit.response.response;
        if std::mem::take(fresh) {
            response.request_focus();
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
            edit.state.cursor.set_char_range(Some(all));
            edit.state.store(ui.ctx(), response.id);
        } else if response.lost_focus() || !response.has_focus() {
            let name = text.trim().to_string();
            if !ui.input(|i| i.key_pressed(Key::Escape)) && !name.is_empty() && row_name(scene, id) != Some(&name) {
                actions.push(Action::Change(cmd::rename(scene, id, &name).map_err(|e| e.to_string())));
            }
            self.renaming = None;
        }
        true
    }

    fn ruler(&mut self, ui: &mut Ui, area: Rect, frames: Range<i32>, scene: &Scene, player: &mut Player) {
        let response = ui.interact(area, ui.scope_id().with("ruler"), Sense::click_and_drag());
        if let Some(pointer) = response.interact_pointer_pos()
            && (response.dragged_by(PointerButton::Primary)
                || response.clicked()
                || response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()))
        {
            player.seek(self.frame_at(pointer.x, area));
        }
        response.context_menu(|ui| self.shows.menu(ui));
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, theme::BAR);
        let color = ui.visuals().text_color();
        let spacing = number_spacing(self.width);
        for frame in frames.start.max(0)..frames.end.min(player.length()) {
            // People count from 1, and expect a number on the first frame.
            let numbered = frame == 0 || (frame + 1) % spacing == 0;
            if !numbered && self.width < 5.0 {
                continue;
            }
            let x = self.x(frame, area);
            let height = if numbered { 7.0 } else { 3.0 };
            painter.vline(x, area.bottom() - height..=area.bottom(), Stroke::new(1.0, color.gamma_multiply(0.5)));
            let clear = frame == 0 || (frame as f32 * self.width) >= 20.0;
            // Leaves room for the playhead's own number.
            let hidden = (frame - player.frame()).abs() as f32 * self.width < 24.0;
            if numbered && clear && !hidden {
                let at = pos2(x + self.width / 2.0, area.top() + 9.0);
                painter.text(at, Align2::CENTER_CENTER, frame + 1, FontId::proportional(11.0), color.gamma_multiply(0.8));
            }
        }
        // Notes that aren't done yet.
        let mut notes = scene.info.notes();
        notes.retain(|n| !n.done && frames.contains(&n.frame));
        for note in &notes {
            let corner = pos2(self.x(note.frame, area), area.top());
            painter.add(Shape::convex_polygon(vec![corner, corner + vec2(8.0, 0.0), corner + vec2(0.0, 8.0)], RATE, Stroke::NONE));
        }
        if let Some(at) = response.hover_pos().map(|p| self.frame_at(p.x, area))
            && notes.iter().any(|n| n.frame == at)
        {
            response.on_hover_ui_at_pointer(|ui| notes.iter().filter(|n| n.frame == at).for_each(|n| drop(ui.label(&n.text))));
        }
        let x = self.x(player.frame(), area);
        let number = painter.layout_no_wrap((player.frame() + 1).to_string(), theme::bold(11.0), theme::ON_ACCENT);
        let size = vec2((number.size().x + 8.0).max(self.width), 16.0);
        let flag = Rect::from_center_size(pos2(x + self.width / 2.0, area.top() + 9.0), size);
        painter.rect_filled(flag, 4.0, PLAYHEAD);
        let point = [vec2(-4.0, -0.5), vec2(4.0, -0.5), vec2(0.0, 4.5)].map(|d| pos2(flag.center().x, flag.bottom()) + d);
        painter.add(Shape::convex_polygon(point.to_vec(), PLAYHEAD, Stroke::NONE));
        painter.galley(flag.center() - number.size() / 2.0, number, theme::ON_ACCENT);
        painter.vline(x + self.width / 2.0, flag.bottom()..=area.bottom(), Stroke::new(1.5, PLAYHEAD));
    }
}

const PLAYHEAD: Color32 = theme::PLAYHEAD;
/// Stretches from one marker to the next.
const RATE: Color32 = Color32::from_rgb(222, 170, 60);
pub const SELECTED: Color32 = Color32::from_rgb(76, 54, 66);
pub const DRAWING: Color32 = theme::DRAWING;
/// What is selected on the tracks.
const CHOSEN: Color32 = theme::ACCENT;
pub const NODE: Color32 = theme::EFFECT;

/// Whether what a layer shows first comes from files.
fn shows_files(scene: &Scene, layer: &Id) -> bool {
    let Some(first) = scene.placed_on(layer).first().copied() else { return false };
    let bitmap = |g: &std::sync::Arc<studio_model::Group>| g.nodes.iter().filter_map(|n| scene.nodes.get(n)).find(|n| n.drawing.is_some()).is_some_and(|n| n.kind == cmd::BITMAP);
    cmd::plays_files(scene, first) || scene.groups.get(first).is_some_and(bitmap)
}

/// What a row is, at a glance.
fn row_icon(look: Look, id: &Id) -> (Icon, Color32) {
    let scene = look.scene;
    let Some(layer) = scene.layers.get(id) else { return (theme::icons::FOLDER, theme::GROUP) };
    match cmd::layer_holds(scene, id) {
        Some(holds) if shows_files(scene, id) => {
            let color = if holds == Holds::Drawings { theme::DRAWING } else { theme::EFFECT };
            (theme::icons::PICTURE, color.lerp_to_gamma(Color32::WHITE, 0.25))
        }
        Some(Holds::Drawings) => (node_icon(look, scene.placed_on(id)[0]).unwrap_or(studio_compiler::icons::BRUSH), theme::DRAWING.lerp_to_gamma(Color32::WHITE, 0.25)),
        Some(Holds::Effects) => (theme::icons::EFFECT, theme::EFFECT.lerp_to_gamma(Color32::WHITE, 0.25)),
        None if !layer.sounds.is_empty() => (theme::icons::SOUND, theme::SOUND),
        None => (theme::icons::EMPTY, theme::WEAK),
    }
}

/// The icon of a node with tools, which is that of the first one.
fn node_icon(look: Look, id: &Id) -> Option<Icon> {
    let node = look.scene.nodes.get(id)?;
    Some(look.registry.get(&node.kind, node.kind_version)?.tools().first()?.icon)
}

/// Points down when open and right when closed.
fn triangle(at: Pos2, open: bool, color: Color32) -> Shape {
    let points = if open { [[-4.0, -2.5], [4.0, -2.5], [0.0, 3.0]] } else { [[-2.5, -4.0], [3.0, 0.0], [-2.5, 4.0]] };
    Shape::convex_polygon(points.map(|p| at + Vec2::from(p)).to_vec(), color, Stroke::NONE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Editor, commands as cmd};

    #[test]
    fn rows_are_front_to_back_and_closed_groups_hide_theirs() {
        let mut e = Editor::new(Scene::new("Shot", 10));
        let mut add = |parent: &Id, name: &str, group: bool| {
            let f = if group { cmd::add_group } else { cmd::add_layer };
            let (t, id) = f(e.scene(), parent, name).unwrap();
            e.apply(t).unwrap();
            id
        };
        add(&Id::root(), "back", false);
        let body = add(&Id::root(), "body", true);
        add(&body, "leg", false);
        add(&body, "arm", false);
        let mut scene = e.scene().clone();
        let names = |scene: &Scene, closed: &[Id]| -> Vec<(String, usize)> {
            let closed = closed.iter().cloned().collect();
            rows(scene, &closed).iter().map(|r| (r.name.to_string(), r.depth)).collect()
        };
        let row = |name: &str, depth| (name.to_string(), depth);
        assert_eq!(names(&scene, &[]), [row("body", 0), row("arm", 1), row("leg", 1), row("back", 0)]);
        assert_eq!(names(&scene, std::slice::from_ref(&body)), [row("body", 0), row("back", 0)]);
        // A group inside itself must not hang.
        let groups = std::sync::Arc::make_mut(&mut scene.groups);
        std::sync::Arc::make_mut(groups.get_mut(&body).unwrap()).rows.push(body.clone());
        assert_eq!(names(&scene, &[]).len(), 4);
    }

    #[test]
    fn cel_starts_agree_with_what_the_block_shows() {
        let cels: Vec<Id> = (0..3).map(|_| Id::new("c")).collect();
        for (looping, content, visible) in [(true, 8, 30), (false, 8, 30), (true, 8, 5), (false, 1, 1), (true, 1, 4), (true, 0, 4)] {
            let mut block = Block::new(Id::new("g"), 10, content);
            (block.visible_length, block.looping) = (visible, looping);
            block.cels = [0, 3, 6].into_iter().zip(cels.clone()).collect();
            for range in [0..100, 15..23, 20..21, 39..60, 0..10] {
                let expected: Vec<i32> = range
                    .clone()
                    .filter(|f| block.local_frame(*f).is_some_and(|local| {
                        let held = *f > block.start && !looping && f - block.start >= content;
                        !held && block.cel_at(local).unwrap().0 == local
                    }))
                    .collect();
                let starts = cel_starts(&block, range.clone());
                assert_eq!(starts.iter().map(|s| s.0).collect::<Vec<_>>(), expected, "{looping} {content} {visible} {range:?}");
                for (frame, cel, repeat) in starts {
                    assert_eq!(block.cel_at(block.local_frame(frame).unwrap()).unwrap().1, cel);
                    assert_eq!(repeat, frame >= 10 + content);
                }
            }
        }
        // An absurd length must not take forever.
        let mut block = Block::new(Id::new("g"), 0, 1);
        (block.visible_length, block.looping, block.cels) = (i32::MAX, true, vec![(0, Id::new("c"))]);
        assert_eq!(cel_starts(&block, 5..9).len(), 4);
    }

    /// A window with only a timeline in it.
    struct Test {
        ctx: egui::Context,
        timeline: Timeline,
        player: Player,
        editor: Editor,
        compiler: Compiler,
        selected: Option<Id>,
        inside: Option<Id>,
        said: Option<String>,
        new: Option<(NewRow, Option<Id>)>,
        within: Option<Id>,
        sounds: Sounds,
        time: f64,
        /// Where each text was painted last.
        texts: Vec<(String, Pos2)>,
    }

    /// The texts among some shapes, with the middle of each.
    fn texts(shape: &Shape, out: &mut Vec<(String, Pos2)>) {
        match shape {
            Shape::Vec(all) => all.iter().for_each(|s| texts(s, out)),
            Shape::Text(t) => out.push((t.galley.text().into(), t.visual_bounding_rect().center())),
            _ => {}
        }
    }

    const NONE: Modifiers = Modifiers::NONE;

    impl Test {
        /// Drawing layers called a, b and c from front to back, with a drawing
        /// on frames 4 to 9.
        fn new() -> Test {
            let mut editor = Editor::new(Scene::new("Shot", 48));
            editor.set_catalog(Registry::builtin().catalog().into());
            for name in ["c", "b", "a"] {
                let (t, layer) = cmd::add_drawing_layer(editor.scene(), &Id::root(), name, 4).unwrap();
                editor.apply(t).unwrap();
                let block = editor.scene().layers[&layer].blocks[0].clone();
                let t = cmd::resize_block(editor.scene(), &block, 6).unwrap();
                editor.apply(t).unwrap();
            }
            let (ctx, timeline, player) = (egui::Context::default(), Timeline::new(), Player::new(48, [24, 1]));
            let mut t = Test { ctx, timeline, player, editor, compiler: Compiler::new(Registry::builtin()), selected: None, inside: None, within: None, said: None, new: None, sounds: Sounds::default(), time: 0.0, texts: vec![] };
            t.frame(vec![Event::PointerMoved(pos2(1000.0, 390.0))], NONE);
            t.frame(vec![], NONE);
            t
        }

        fn frame(&mut self, events: Vec<Event>, modifiers: Modifiers) {
            self.time += 0.03;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 400.0)));
            let events = std::iter::once(Event::ModifiersChanged(modifiers)).chain(events).collect();
            let input = egui::RawInput { screen_rect, events, time: Some(self.time), ..Default::default() };
            let mut actions = vec![];
            let (scene, bypassed) = (self.editor.scene().clone(), HashSet::new());
            let mut output = self.ctx.clone().run_ui(input, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    let look = Look { scene: &scene, compiler: &self.compiler, registry: self.compiler.registry(), selected: self.selected.as_ref(), within: self.within.as_ref(), node: self.inside.as_ref(), bypassed: &bypassed, page: [1920, 1080], sounds: &self.sounds, rate: [24, 1], refers: false };
                    actions.extend(self.timeline.ui(ui, look, &mut self.player));
                });
            });
            output.textures_delta.clear();
            self.texts.clear();
            output.shapes.iter().for_each(|s| texts(&s.shape, &mut self.texts));
            for action in actions {
                match action {
                    Action::Change(Ok(t)) => self.editor.apply(t).unwrap(),
                    Action::Change(Err(e)) | Action::Say(e) => self.said = Some(e),
                    Action::Select(id) => (self.selected, self.inside, self.within) = (Some(id), None, None),
                    Action::Inside { layer, node } => {
                        let scene = self.editor.scene();
                        self.within = scene.group_of(&node).filter(|g| scene.placed_with(g).is_some()).cloned();
                        (self.selected, self.inside) = (layer, Some(node));
                    }
                    Action::Part { .. } | Action::Import { .. } | Action::Refer(_) => {}
                    Action::New { what, above } => self.new = Some((what, above)),
                }
            }
        }

        /// The middle of a frame on a row.
        fn at(&self, frame: i32, row: usize) -> Pos2 {
            let area = Rect::from_min_max(pos2(NAMES, RULER + self.timeline.marks_height()), pos2(1280.0, 400.0));
            pos2(self.timeline.x(frame, area) + self.timeline.width / 2.0, self.timeline.row_rect(row, area).center().y)
        }
        fn name(&self, row: usize) -> Pos2 {
            pos2(100.0, self.at(0, row).y)
        }

        fn drag(&mut self, from: Pos2, to: Pos2, modifiers: Modifiers) {
            let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers };
            self.frame(vec![Event::PointerMoved(from)], modifiers);
            self.frame(vec![press(from, true)], modifiers);
            for i in 1..=8 {
                self.frame(vec![Event::PointerMoved(from + (to - from) * i as f32 / 8.0)], modifiers);
            }
            self.frame(vec![press(to, false)], modifiers);
            // Not a double click.
            self.time += 1.0;
            self.frame(vec![], NONE);
        }
        fn click(&mut self, at: Pos2, modifiers: Modifiers) {
            self.drag(at, at, modifiers);
        }
        /// Goes to a frame, and waits until the rows are in their places.
        fn go(&mut self, frame: i32) {
            self.player.seek(frame);
            self.frame(vec![], NONE);
            self.time += 1.0;
            self.frame(vec![], NONE);
        }
        fn key(&mut self, modifiers: Modifiers, key: Key) {
            let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            self.frame(vec![event(true)], modifiers);
            self.frame(vec![event(false)], NONE);
            self.frame(vec![], NONE);
        }
        fn add(&mut self, name: &str) {
            self.key(Modifiers::SHIFT, Key::A);
            self.frame(vec![Event::Text(name.into())], NONE);
            self.key(NONE, Key::Enter);
        }

        /// Each row with the frames of its blocks.
        fn rows(&self) -> String {
            let scene = self.editor.scene();
            let blocks = |id: &Id| {
                let mut all: Vec<(i32, i32)> =
                    scene.layers.get(id).into_iter().flat_map(|l| &l.blocks).map(|b| (scene.blocks[b].start, scene.blocks[b].end())).collect();
                all.sort();
                all.iter().map(|(a, b)| format!(" {a}-{b}")).collect::<String>()
            };
            rows(scene, &HashSet::new()).iter().map(|r| format!("{}{}{}", ">".repeat(r.depth), r.name, blocks(r.id))).collect::<Vec<_>>().join(", ")
        }
    }

    #[test]
    fn every_node_can_be_added() {
        let kinds: Vec<(String, bool)> = Test::new().compiler.registry().types().map(|t| (t.id().to_string(), t.asks_files())).collect();
        for (kind, imports) in kinds {
            // With and without a layer that it could go on.
            for selected in [true, false] {
                let mut t = Test::new();
                t.selected = if selected { t.editor.scene().groups[&Id::root()].rows.first().cloned() } else { None };
                let count = |t: &Test| t.editor.scene().nodes.values().filter(|n| n.kind == kind).count();
                let before = count(&t);
                t.timeline.want(Item::Kind(kind.clone()));
                t.frame(vec![], NONE);
                // These start with choosing a file.
                assert!(count(&t) > before || imports, "{kind} {selected} {:?}", t.said);
                if let Some(node) = t.inside.clone() {
                    assert_eq!(t.editor.scene().nodes[&node].kind, kind);
                }
                assert!(t.editor.problems().is_empty());
            }
        }
    }

    #[test]
    fn nodes_beside_a_brush_get_its_timing() {
        let mut t = Test::new();
        t.selected = None;
        t.add("brush");
        // A node on a layer, without a group.
        let brush = t.inside.clone().unwrap();
        let layer = t.editor.scene().layer_of(&brush).unwrap().clone();
        assert_eq!(t.rows(), "layer 1 0-1, a 4-10, b 4-10, c 4-10");
        for (name, kind) in [("fill", cmd::FILL), ("drawing peg", cmd::DRAWING_PEG)] {
            t.selected = Some(layer.clone());
            t.add(name);
            let node = t.inside.clone().unwrap();
            assert_eq!((&*t.editor.scene().nodes[&node].kind, t.said.take()), (kind, None));
            assert_eq!(t.editor.scene().follows(&node, 0).map(|f| f.0), Some(&layer), "{kind}");
        }
        t.selected = Some(layer.clone());
        t.add("lip-sync");
        let timed = t.editor.scene().wires.values().any(|w| w.to == brush && Some(&w.from) == t.inside.as_ref());
        assert!(timed, "{:?}", t.said);
        assert_eq!(t.rows(), "layer 1 0-1, a 4-10, b 4-10, c 4-10");
        t.selected = Some(layer);
        t.add("brush");
        assert_eq!(t.rows(), "layer 2 0-1, layer 1 0-1, a 4-10, b 4-10, c 4-10");
        assert!(t.editor.problems().is_empty());
    }

    #[test]
    fn a_fill_gets_frames_of_its_own() {
        for (name, kind) in [("fill", cmd::FILL), ("brush", cmd::STROKE)] {
            let mut t = Test::new();
            let before = t.editor.scene().nodes.len();
            // Also where the selected layer has no drawing on this frame.
            t.selected = t.editor.scene().groups[&Id::root()].rows.first().cloned();
            t.add(name);
            let (scene, node) = (t.editor.scene(), t.inside.clone().unwrap());
            assert_eq!((t.rows(), scene.nodes.len()), ("layer 1 0-1, a 4-10, b 4-10, c 4-10".into(), before + 1));
            let layer = scene.layer_of(&node).unwrap().clone();
            assert_eq!((&*scene.nodes[&node].kind, scene.cel_at(&layer, 0).is_some(), t.said.take()), (kind, true, None));
            // Its block works like any other. A later drawing is the same type of node.
            t.drag(t.at(0, 0) + vec2(t.timeline.width / 2.0 - 1.0, 0.0), t.at(5, 0) + vec2(t.timeline.width / 2.0, 0.0), NONE);
            assert_eq!(t.rows(), "layer 1 0-6, a 4-10, b 4-10, c 4-10");
            t.editor.apply(cmd::add_drawing(t.editor.scene(), &layer, 8).unwrap().0).unwrap();
            assert!(t.editor.scene().placed_on(&layer).iter().all(|p| t.editor.scene().nodes[*p].kind == kind));
            assert!(t.editor.problems().is_empty());
        }
        // An empty layer that is selected is used.
        let mut t = Test::new();
        let (change, layer) = cmd::add_layer(t.editor.scene(), &Id::root(), "colors").unwrap();
        t.editor.apply(change).unwrap();
        t.selected = Some(layer);
        t.add("fill");
        assert_eq!(t.rows(), "colors 0-1, a 4-10, b 4-10, c 4-10");
    }

    #[test]
    fn a_closed_row_hides_everything_in_it_and_tags_add_none() {
        let mut t = Test::new();
        let root = Id::root();
        let [a, b, c] = [0, 1, 2].map(|i| t.editor.scene().groups[&root].rows[i].clone());
        let (change, inner) = cmd::group_items(t.editor.scene(), &[a.clone(), b.clone()], "inner").unwrap();
        t.editor.apply(change).unwrap();
        let (change, outer) = cmd::group_items(t.editor.scene(), &[inner.clone(), c], "outer").unwrap();
        t.editor.apply(change).unwrap();
        let (change, blur) = cmd::add_graph_node(t.editor.scene(), &inner, Node::new("core.blur"), None).unwrap();
        t.editor.apply(change).unwrap();
        let shown = |t: &mut Test| {
            t.frame(vec![], NONE);
            let scene = t.editor.scene().clone();
            let look = Look { scene: &scene, compiler: &t.compiler, registry: t.compiler.registry(), selected: None, within: None, node: None, bypassed: &HashSet::new(), page: [1920, 1080], sounds: &t.sounds, rate: [24, 1], refers: false };
            t.timeline.rows(look).iter().map(|r| format!("{}{}", ">".repeat(r.depth), r.name)).collect::<Vec<_>>().join(", ")
        };
        t.go(5);
        let scene = t.editor.scene();
        let all = [scene.nodes_in(scene.placed_on(&a)[0]).into_iter().cloned().collect(), vec![blur, b, inner.clone()]].concat();
        t.editor.apply(cmd::set_tagged(t.editor.scene(), &all, Some(Tag::Mint)).unwrap()).unwrap();
        assert_eq!(shown(&mut t), "outer, >inner, >>a, >>b, >c");
        t.timeline.opened.insert(a.clone());
        assert_eq!(shown(&mut t), "outer, >inner, >>a, >>>Brush, >>>Fill, >>b, >c");
        t.timeline.closed.insert(inner);
        assert_eq!(shown(&mut t), "outer, >inner, >c");
        t.timeline.closed.insert(outer);
        assert_eq!(shown(&mut t), "outer");
    }

    #[test]
    fn blocks_can_be_moved_resized_copied_and_deleted() {
        let mut t = Test::new();
        assert_eq!(t.rows(), "a 4-10, b 4-10, c 4-10");
        t.drag(t.at(6, 0), t.at(11, 0), NONE);
        assert_eq!(t.rows(), "a 9-15, b 4-10, c 4-10");
        // It stays inside the scene, and goes to other layers.
        t.drag(t.at(10, 0), t.at(0, 0), NONE);
        t.drag(t.at(6, 1), t.at(16, 2), NONE);
        assert_eq!(t.rows(), "a 0-6, b, c 4-10 14-20");
        // Onto another block, it stops at the last place that was free.
        t.drag(t.at(16, 2), t.at(8, 2), NONE);
        assert_eq!(t.rows(), "a 0-6, b, c 4-10 10-16");
        t.drag(t.at(14, 2), t.at(20, 1), Modifiers::COMMAND);
        assert_eq!(t.rows(), "a 0-6, b 16-22, c 4-10 10-16");
        t.editor.undo();

        let end = |t: &Test, frame: i32, row: usize| t.at(frame, row) - vec2(t.timeline.width / 2.0 + 1.0, 0.0);
        t.drag(end(&t, 6, 0), t.at(12, 0), NONE);
        assert_eq!(t.rows(), "a 0-12, b, c 4-10 10-16");
        // The next block is in the way.
        t.drag(end(&t, 10, 2), t.at(30, 2), NONE);
        assert_eq!(t.rows(), "a 0-12, b, c 4-10 10-16");
        let start = t.at(4, 2) - vec2(t.timeline.width / 2.0 - 1.0, 0.0);
        t.drag(start, t.at(1, 2), NONE);
        assert_eq!(t.rows(), "a 0-12, b, c 2-10 10-16");

        t.click(t.at(3, 0), NONE);
        t.click(t.at(12, 2), Modifiers::SHIFT);
        t.key(NONE, Key::X);
        assert_eq!(t.rows(), "a, b, c 2-10");
        t.key(NONE, Key::X);
        assert!(t.said.take().is_some() && t.rows() == "a, b, c 2-10", "a click on a track never deletes the layer");

        // Duplicates follow the pointer until a click.
        t.click(t.at(5, 2), NONE);
        t.key(Modifiers::SHIFT, Key::D);
        t.frame(vec![Event::PointerMoved(t.at(25, 0))], NONE);
        t.click(t.at(25, 0), NONE);
        assert_eq!(t.rows(), "a 22-30, b, c 2-10");
        t.player.seek(33);
        t.frame(vec![Event::Copy], Modifiers::COMMAND);
        t.frame(vec![Event::Paste("anything".into())], Modifiers::COMMAND);
        t.frame(vec![], NONE);
        assert_eq!(t.rows(), "a 22-30 33-41, b, c 2-10");
        // A box selects blocks.
        t.drag(t.at(19, 1), t.at(47, 0), NONE);
        t.key(NONE, Key::Delete);
        assert_eq!(t.rows(), "a, b, c 2-10");
    }

    #[test]
    fn effects_go_on_layers_and_their_keyframes_can_be_edited() {
        let mut t = Test::new();
        // With a drawing layer selected, an effect gets a layer in front of it.
        t.click(t.name(1), NONE);
        t.add("opa");
        assert_eq!(t.rows(), "a 4-10, opacity 0-48, b 4-10, c 4-10");
        // An empty layer takes the effect itself.
        t.add("layer");
        assert_eq!(t.rows(), "a 4-10, layer 1, opacity 0-48, b 4-10, c 4-10");
        t.add("trans");
        assert_eq!(t.rows(), "a 4-10, layer 1 0-48, opacity 0-48, b 4-10, c 4-10");
        let transform = t.editor.scene().nodes.values().find(|n| n.kind == "core.transform").unwrap();
        assert_eq!(transform.params[0].1.as_float(), Ok(960.0));
        t.add("trans");
        assert!(t.said.take().unwrap().contains("already"));

        let fade = t.editor.scene().nodes.iter().find(|(_, n)| n.kind == "core.opacity").unwrap().0.clone();
        let layer = t.editor.scene().layers.iter().find(|(_, l)| l.name == "opacity").unwrap().0.clone();
        for frame in [5, 20] {
            let change = insert_keys(t.editor.scene(), t.compiler.registry(), t.editor.scene().effect_at(&layer, frame), None).unwrap();
            t.editor.apply(change).unwrap();
        }
        let frames = |t: &Test| t.editor.scene().nodes[&fade].keys.get("opacity").map_or(vec![], |k| k.iter().map(|k| k.frame).collect());
        t.drag(t.at(5, 2), t.at(9, 2), NONE);
        assert_eq!(frames(&t), [9, 20]);
        t.click(t.at(20, 2), NONE);
        assert_eq!(t.player.frame(), 20);
        t.key(Modifiers::SHIFT, Key::D);
        t.frame(vec![Event::PointerMoved(t.at(30, 2))], NONE);
        t.click(t.at(30, 2), NONE);
        assert_eq!(frames(&t), [9, 20, 30]);
        t.click(t.at(9, 2), NONE);
        t.click(t.at(20, 2), Modifiers::SHIFT);
        t.key(NONE, Key::X);
        assert_eq!(frames(&t), [30]);
        t.click(t.at(30, 2), NONE);
        t.key(NONE, Key::Delete);
        assert_eq!(frames(&t), []);
    }

    #[test]
    fn an_open_layer_shows_what_is_in_the_drawing_of_this_frame() {
        let mut t = Test::new();
        t.selected = None;
        let a = t.editor.scene().groups[&Id::root()].rows[0].clone();
        let first = t.editor.scene().placed_on(&a)[0].clone();
        let (change, _) = cmd::add_drawing(t.editor.scene(), &a, 12).unwrap();
        t.editor.apply(change).unwrap();
        let names = |t: &Test| {
            let scene = t.editor.scene().clone();
            let look = Look { scene: &scene, compiler: &t.compiler, registry: t.compiler.registry(), selected: None, within: None, node: None, bypassed: &HashSet::new(), page: [1920, 1080], sounds: &t.sounds, rate: [24, 1], refers: false };
            t.timeline.rows(look).iter().map(|r| format!("{}{}", ">".repeat(r.depth), r.name)).collect::<Vec<_>>().join(", ")
        };
        t.go(6);
        t.click(pos2(12.0, t.name(0).y), NONE);
        t.go(6);
        let usual = "a, >Brush, >Fill, b, c";
        assert_eq!(names(&t), usual);
        // An effect that is added while something in it is selected goes in there, on a
        // layer that counts from the start of the drawing.
        t.click(t.name(2), NONE);
        t.add("opacity");
        let with = "a, >opacity, >Brush, >Fill, b, c";
        assert_eq!((names(&t).as_str(), t.said.take()), (with, None));
        let layer = t.editor.scene().groups[&first].rows[0].clone();
        let block = |t: &Test| { let b = &t.editor.scene().blocks[&t.editor.scene().layers[&layer].blocks[0]]; (b.start, b.end()) };
        assert_eq!(block(&t), (0, 6));
        t.go(6);
        // It is painted, and can be dragged, where it is in the scene.
        t.drag(t.at(9, 1) + vec2(t.timeline.width / 2.0 - 1.0, 0.0), t.at(7, 1) + vec2(t.timeline.width / 2.0, 0.0), NONE);
        assert_eq!(block(&t), (0, 4));
        t.drag(t.at(5, 1), t.at(6, 1), NONE);
        assert_eq!(block(&t), (1, 5));
        // The next drawing doesn't have it. The rows below go to their places smoothly.
        let below = |t: &Test, row: usize| t.name(row).y;
        let (with_y, usual_y) = (below(&t, 4), below(&t, 3));
        t.player.seek(12);
        t.frame(vec![], NONE);
        t.frame(vec![], NONE);
        assert_eq!(names(&t), usual);
        let now = below(&t, 3);
        assert!(now > usual_y && now < with_y, "{usual_y} {now} {with_y}");
        t.go(12);
        assert_eq!(below(&t, 3), usual_y);
        t.go(20);
        assert_eq!((names(&t).as_str(), below(&t, 1)), ("a, b, c", t.name(0).y + ROW));
        // Or they stay, with room for the drawing that has the most.
        t.timeline.shows.reserve = true;
        for (frame, row) in [(6, 4), (12, 3), (20, 1)] {
            t.go(frame);
            assert_eq!(below(&t, row), with_y);
        }
        // Playing leaves the rows alone.
        t.go(6);
        t.player.play(0.0);
        t.player.seek(12);
        t.frame(vec![], NONE);
        if t.player.playing() {
            assert_eq!(names(&t), with);
        }
    }

    #[test]
    fn keyframes_of_nodes_without_a_block_have_rows_of_their_own() {
        let mut t = Test::new();
        t.go(5);
        let root = Id::root();
        let layer = |t: &Test, name: &str| t.editor.scene().layers.iter().find(|(_, l)| l.name == name).unwrap().0.clone();
        let a = layer(&t, "a");
        let block = t.editor.scene().layers[&a].blocks[0].clone();
        let group = t.editor.scene().blocks[&block].places.clone();
        let (change, drawn) = cmd::add_part(t.editor.scene(), &group, Node::new("core.drawOn")).unwrap();
        t.editor.apply(change).unwrap();
        let (change, blur) = cmd::add_graph_node(t.editor.scene(), &root, Node::new("core.blur"), [0.0; 2]).unwrap();
        t.editor.apply(change).unwrap();
        let names = |t: &Test| {
            let (scene, none) = (t.editor.scene().clone(), HashSet::new());
            let look = Look { scene: &scene, compiler: &t.compiler, registry: t.compiler.registry(), selected: None, within: None, node: None, bypassed: &none, page: [1920, 1080], sounds: &t.sounds, rate: [24, 1], refers: false };
            t.timeline.rows(look).iter().map(|r| format!("{}{}", ">".repeat(r.depth), r.name)).collect::<Vec<_>>().join(", ")
        };
        let key = |t: &mut Test, node: &Id, name: &str, frame: i32| {
            let change = cmd::add_keys(t.editor.scene(), node, &[(name, 1.0)], frame).unwrap();
            t.editor.apply(change).unwrap();
            t.frame(vec![], NONE);
        };
        let frames = |t: &Test, node: &Id| t.editor.scene().nodes[node].keys.values().flatten().map(|k| k.frame).collect::<Vec<_>>();
        assert_eq!(names(&t), "a, b, c", "nodes without keyframes have none");
        key(&mut t, &drawn, "end", 0);
        key(&mut t, &drawn, "end", 3);
        key(&mut t, &blur, "radius", 7);
        assert_eq!(names(&t), "a, >Brush, >Draw On, >Fill, b, c, Fast blur");

        // They are where the block shows them, and dragging one moves it there.
        t.drag(t.at(7, 2), t.at(9, 2), NONE);
        assert_eq!((frames(&t, &drawn), &t.selected, &t.inside), (vec![0, 5], &Some(a.clone()), &Some(drawn.clone())));
        t.drag(t.at(7, 6), t.at(12, 6), NONE);
        assert_eq!((frames(&t, &blur), &t.selected, &t.inside), (vec![12], &None, &Some(blur.clone())));
        t.click(t.name(2), NONE);
        assert_eq!((&t.selected, &t.inside), (&Some(a.clone()), &Some(drawn.clone())));
        // Trimming the block leaves the rest on the same frames of the scene.
        t.drag(t.at(4, 0) - vec2(t.timeline.width / 2.0 - 1.0, 0.0), t.at(6, 0) - vec2(t.timeline.width / 2.0 - 1.0, 0.0), NONE);
        assert_eq!((t.editor.scene().blocks[&block].start, frames(&t, &drawn)), (6, vec![-2, 3]));
        // A box selects them, and Delete takes them away.
        t.go(7);
        t.drag(t.at(8, 2), t.at(10, 2), Modifiers::SHIFT);
        t.key(NONE, Key::X);
        assert_eq!(frames(&t, &drawn), [-2]);

        // The next drawing on the layer has rows of its own, on its own frames.
        let (change, second) = cmd::add_drawing(t.editor.scene(), &a, 20).unwrap();
        t.editor.apply(change).unwrap();
        let group = t.editor.scene().blocks[&second].places.clone();
        let (change, other) = cmd::add_part(t.editor.scene(), &group, Node::new("core.drawOn")).unwrap();
        t.editor.apply(change).unwrap();
        key(&mut t, &other, "end", 0);
        t.go(12);
        assert_eq!(names(&t), "a, b, c, Fast blur", "between them there are none");
        t.go(20);
        assert_eq!(names(&t), "a, >Brush, >Draw On, >Fill, b, c, Fast blur");
        t.click(t.at(20, 2), NONE);
        assert_eq!((t.player.frame(), &t.inside), (20, &Some(other.clone())));

        // A row dropped on them goes below their layer.
        t.drag(t.name(5), t.name(2), NONE);
        assert_eq!(names(&t), "a, >Brush, >Draw On, >Fill, c, b, Fast blur");
        // The triangle hides them, and so does the menu.
        t.click(pos2(12.0, t.name(0).y), NONE);
        assert_eq!(names(&t), "a, c, b, Fast blur");
        t.timeline.shows.keys = false;
        assert_eq!(names(&t), "a, c, b");
        // Any other drawing can be opened too, and stays open.
        t.go(5);
        t.click(pos2(12.0, t.name(2).y), NONE);
        t.go(5);
        assert_eq!(names(&t), "a, c, b, >Brush, >Fill");
        let row = t.name(4);
        t.click(row, NONE);
        let fill = t.inside.clone().unwrap();
        assert_eq!((&*t.editor.scene().nodes[&fill].kind, t.selected.clone()), (cmd::FILL, Some(layer(&t, "b"))));
        t.click(pos2(12.0, t.name(2).y), NONE);
        assert_eq!(names(&t), "a, c, b");
    }

    #[test]
    fn timing_marks_have_a_row_and_can_be_dragged() {
        let mut t = Test::new();
        let (change, marks) = cmd::add_graph_node(t.editor.scene(), &Id::root(), Node::new(cmd::TIMING_MARKS), None).unwrap();
        t.editor.apply(change).unwrap();
        for frame in [4, 10] {
            t.editor.apply(cmd::add_list_key(t.editor.scene(), &marks, cmd::MARKS, &std::sync::Arc::default(), frame).unwrap()).unwrap();
        }
        t.frame(vec![], NONE);
        let row = t.editor.scene().layers.len();
        t.drag(t.at(4, row), t.at(7, row), NONE);
        let on = |t: &Test| t.editor.scene().nodes[&marks].keys[cmd::MARKS].iter().map(|k| k.frame).collect::<Vec<_>>();
        assert_eq!((on(&t), t.inside.clone()), (vec![7, 10], Some(marks.clone())));
        t.key(NONE, Key::Delete);
        assert_eq!(on(&t), [10]);
    }

    #[test]
    fn keyframes_can_be_copied_to_another_frame_or_node() {
        let mut t = Test::new();
        let blocks: Vec<(Id, Id)> = ["a", "b"].map(|name| {
            let layer = t.editor.scene().layers.iter().find(|(_, l)| l.name == name).unwrap();
            (layer.0.clone(), layer.1.blocks[0].clone())
        }).to_vec();
        let mut nodes = vec![];
        for (_, block) in &blocks {
            let group = t.editor.scene().blocks[block].places.clone();
            let (change, node) = cmd::add_part(t.editor.scene(), &group, Node::new("core.drawOn")).unwrap();
            t.editor.apply(change).unwrap();
            nodes.push(node);
        }
        // From here on, b starts 10 frames later than a.
        t.editor.apply(cmd::move_blocks(t.editor.scene(), &[(blocks[1].1.clone(), 14, blocks[1].0.clone())]).unwrap()).unwrap();
        for (frame, value) in [(0, 0.0), (2, 80.0)] {
            t.editor.apply(cmd::add_keys(t.editor.scene(), &nodes[0], &[("end", value)], frame).unwrap()).unwrap();
        }
        let hold = cmd::set_ease(t.editor.scene(), &[(nodes[0].clone(), 0)], None, Ease::Hold).unwrap();
        t.editor.apply(hold).unwrap();
        t.frame(vec![], NONE);
        let keys = |t: &Test, node: &Id| t.editor.scene().nodes[node].keys.get("end").map_or(vec![], |k| k.iter().map(|k| (k.frame, k.value, k.ease)).collect());
        let (copy, paste) = (|t: &mut Test, e: Event| t.frame(vec![e], Modifiers::COMMAND), |t: &mut Test, frame: i32| {
            t.player.seek(frame);
            t.frame(vec![Event::Paste("anything".into())], Modifiers::COMMAND);
            t.frame(vec![], NONE);
        });
        t.go(5);
        t.click(t.at(4, 2), NONE);
        t.click(t.at(6, 2), Modifiers::SHIFT);
        copy(&mut t, Event::Copy);
        paste(&mut t, 7);
        let (hold, smooth) = (Ease::Hold, Ease::Smooth);
        assert_eq!(keys(&t, &nodes[0]), [(0, 0.0, hold), (2, 80.0, smooth), (3, 0.0, hold), (5, 80.0, smooth)]);
        // The new ones are selected.
        t.key(NONE, Key::X);
        assert_eq!(keys(&t, &nodes[0]).len(), 2);

        // On another layer, they go to its node of the same type.
        t.click(t.name(4), NONE);
        paste(&mut t, 15);
        assert_eq!((keys(&t, &nodes[1]), keys(&t, &nodes[0]).len()), (vec![(1, 0.0, hold), (3, 80.0, smooth)], 2));
        paste(&mut t, 30);
        assert!(t.said.take().unwrap().contains("Draw On"));
        // A layer without one isn't changed, and neither is the first one.
        t.go(30);
        t.click(t.name(2), NONE);
        paste(&mut t, 5);
        assert!(t.said.take().unwrap().contains("Draw On"));
        t.go(5);
        assert_eq!((keys(&t, &nodes[0]).len(), keys(&t, &nodes[1]).len()), (2, 2));

        t.click(t.at(6, 2), NONE);
        copy(&mut t, Event::Cut);
        t.frame(vec![], NONE);
        assert_eq!(keys(&t, &nodes[0]), [(0, 0.0, hold)]);
        paste(&mut t, 5);
        assert_eq!(keys(&t, &nodes[0]), [(0, 0.0, hold), (1, 80.0, smooth)]);
        // Blocks that are copied later take their place.
        t.click(t.at(5, 0), NONE);
        copy(&mut t, Event::Copy);
        paste(&mut t, 30);
        assert_eq!((t.editor.scene().layers[&blocks[0].0].blocks.len(), keys(&t, &nodes[0]).len()), (2, 2));
    }

    #[test]
    fn nodes_can_be_placed_again_on_their_layer() {
        let mut t = Test::new();
        let root = Id::root();
        let (change, node) = cmd::add_graph_node(t.editor.scene(), &root, Node::new("core.blur"), [0.0; 2]).unwrap();
        t.editor.apply(change).unwrap();
        let look = |t: &Test, f: &dyn Fn(Look) -> Vec<(Entry, Id)>| {
            let scene = t.editor.scene().clone();
            f(Look { scene: &scene, compiler: &t.compiler, registry: t.compiler.registry(), selected: None, within: None, node: None, bypassed: &HashSet::new(), page: [1920, 1080], sounds: &t.sounds, rate: [24, 1], refers: false })
        };
        let all = look(&t, &|l| placeable(l, &root));
        assert_eq!(all.iter().map(|a| (&*a.0.group, &*a.0.name)).collect::<Vec<_>>(), [("Only in the graph", "Fast blur"), ("On the timeline", "a-1"), ("On the timeline", "b-1"), ("On the timeline", "c-1")]);
        let place = |t: &mut Test, frame: i32, name: &str| {
            t.player.seek(frame);
            t.key(Modifiers::SHIFT, Key::P);
            t.frame(vec![Event::Text(name.into())], NONE);
            t.key(NONE, Key::Enter);
        };
        t.click(t.name(1), NONE);
        t.frame(vec![Event::PointerMoved(t.at(30, 1))], NONE);
        place(&mut t, 2, "blur");
        assert_eq!(t.rows(), "fast blur 2-26, a 4-10, b 4-10, c 4-10");
        assert!(!t.editor.scene().groups[&root].nodes.contains(&node));
        place(&mut t, 40, "blur");
        place(&mut t, 20, "b-1");
        assert_eq!(t.rows(), "fast blur 2-26 40-48, a 4-10, b 4-10 20-26, c 4-10");
        place(&mut t, 5, "b-1");
        assert!(t.said.take().unwrap().contains("already"));
    }

    #[test]
    fn a_brush_can_be_connected_to_a_curve_from_the_menu() {
        let mut t = Test::new();
        for name in ["curve", "brush"] {
            t.selected = None;
            t.add(name);
        }
        let find = |t: &Test, kind: &str| t.editor.scene().nodes.iter().find(|(id, n)| n.kind == kind && t.editor.scene().layer_of(id).is_some()).unwrap().0.clone();
        let (brush, curve) = (find(&t, "core.stroke"), find(&t, "core.curve"));
        let wired = |t: &Test| t.editor.scene().wires.values().any(|w| w.from == brush && w.to == curve && w.is_picture());
        assert!(!wired(&t));
        let before = t.editor.scene().clone();
        // On its block, and on the name of its layer.
        for at in [t.at(0, 0), t.name(0)] {
            for pressed in [true, false] {
                let press = Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: NONE };
                t.frame(vec![Event::PointerMoved(at), press], NONE);
            }
            t.frame(vec![], NONE);
            t.frame(vec![], NONE);
            let button = t.texts.iter().find(|s| s.0 == "Connect to...").unwrap_or_else(|| panic!("{:?}", t.texts)).1;
            t.click(button, NONE);
            t.frame(vec![Event::Text("curve".into())], NONE);
            t.key(NONE, Key::Enter);
            assert!(wired(&t), "{:?}", t.said);
            assert!(t.timeline.adding.is_none() && t.editor.problems().is_empty());
            // It is one step to undo.
            t.editor.undo();
            assert_eq!(*t.editor.scene(), before);
            t.time += 1.0;
        }
    }

    #[test]
    fn the_block_of_a_drawing_connects_the_whole_drawing() {
        let mut t = Test::new();
        t.selected = None;
        t.go(6);
        t.add("curve");
        let scene = t.editor.scene();
        let curve = scene.nodes.iter().find(|(_, n)| n.kind == "core.curve").unwrap().0.clone();
        let layer = scene.groups[&Id::root()].rows[1].clone();
        let drawing = scene.placed_on(&layer)[0].clone();
        assert!(scene.groups.contains_key(&drawing));
        let before = scene.clone();
        let right = |t: &mut Test, at: Pos2| {
            for pressed in [true, false] {
                let press = Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: NONE };
                t.frame(vec![Event::PointerMoved(at), press], NONE);
            }
            t.frame(vec![], NONE);
            t.frame(vec![], NONE);
        };
        // Closed, opened, and after its Brush was selected on the row below.
        for step in 0..3 {
            if step == 1 {
                t.click(pos2(12.0, t.name(1).y), NONE);
            }
            if step == 2 {
                let at = t.at(6, 2);
                t.click(at, NONE);
                assert_eq!(t.editor.scene().nodes[t.inside.as_ref().unwrap()].kind, cmd::STROKE);
                right(&mut t, at);
            }
            let at = t.at(6, 1);
            right(&mut t, at);
            let button = t.texts.iter().find(|s| s.0 == "Connect to...").unwrap_or_else(|| panic!("{step} {:?}", t.texts)).1;
            t.click(button, NONE);
            t.frame(vec![Event::Text("curve".into())], NONE);
            t.key(NONE, Key::Enter);
            let from: Vec<&Id> = t.editor.scene().wires.values().filter(|w| w.to == curve && w.is_picture()).map(|w| &w.from).collect();
            assert_eq!(from, [&drawing], "{step} {:?}", t.said);
            t.editor.undo();
            assert_eq!(*t.editor.scene(), before);
            t.time += 1.0;
        }
    }

    #[test]
    fn a_right_click_on_an_empty_place_lists_things_to_add() {
        let mut t = Test::new();
        let right = |t: &mut Test, at: Pos2| {
            let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: NONE };
            t.frame(vec![Event::PointerMoved(at)], NONE);
            t.frame(vec![press(true)], NONE);
            t.frame(vec![press(false)], NONE);
            t.frame(vec![], NONE);
        };
        let at = t.at(6, 0);
        right(&mut t, at);
        assert!(t.timeline.adding.is_none());
        t.time += 1.0;
        // Another one moves it there.
        for frame in [30, 20] {
            let at = t.at(frame, 1);
            right(&mut t, at);
            assert!(t.timeline.adding.is_some());
            t.time += 1.0;
        }
        t.frame(vec![Event::Text("drawing".into())], NONE);
        t.key(NONE, Key::Enter);
        assert_eq!(t.rows(), "a 4-10, b 4-10 20-21, c 4-10");
    }

    #[test]
    fn sounds_can_be_moved_trimmed_and_deleted_beside_drawings() {
        let mut t = Test::new();
        let layer = layers(t.editor.scene())[0].clone();
        let sound = studio_model::Sound::new("steps", "sounds/steps.wav", 6, 10);
        t.editor.apply(cmd::add_sound(t.editor.scene(), &layer, sound).unwrap()).unwrap();
        t.frame(vec![], NONE);
        let sounds = |t: &Test| -> Vec<(usize, i32, i32, i32)> {
            let scene = t.editor.scene();
            let all = layers(scene).into_iter().enumerate().flat_map(|(i, l)| scene.layers[l].sounds.iter().map(move |s| (i, s.start, s.end(), s.from)));
            all.collect()
        };
        let low = |t: &Test, frame: i32, row: usize| t.at(frame, row) + vec2(0.0, 6.0);
        // The upper part of the row still is the block.
        t.drag(t.at(6, 0), t.at(7, 0), NONE);
        assert_eq!(t.rows(), "a 5-11, b 4-10, c 4-10");
        assert_eq!(sounds(&t), [(0, 6, 16, 0)]);
        t.drag(low(&t, 9, 0), low(&t, 12, 1), NONE);
        assert_eq!((sounds(&t), t.rows()), (vec![(1, 9, 19, 0)], "a 5-11, b 4-10, c 4-10".into()));
        // The start, and back again. It has nothing before its beginning.
        let half = vec2(t.timeline.width / 2.0 - 1.0, 0.0);
        t.drag(low(&t, 9, 1) - half, low(&t, 12, 1) - half, NONE);
        assert_eq!(sounds(&t), [(1, 12, 19, 3)]);
        t.drag(low(&t, 12, 1) - half, low(&t, 2, 1) - half, NONE);
        assert_eq!(sounds(&t), [(1, 9, 19, 0)]);
        t.drag(low(&t, 18, 1) + half, low(&t, 14, 1) + half, NONE);
        assert_eq!(sounds(&t), [(1, 9, 15, 0)]);
        t.click(low(&t, 10, 1), NONE);
        t.key(NONE, Key::X);
        assert_eq!((sounds(&t), t.rows()), (vec![], "a 5-11, b 4-10, c 4-10".into()));
    }

    #[test]
    fn a_hold_has_a_row_with_its_markers() {
        let mut t = Test::new();
        t.editor.set_catalog(std::sync::Arc::new(t.compiler.registry().catalog()));
        let (change, hold) = cmd::hold_all(t.editor.scene(), &[(4, 2), (20, 3)]).unwrap();
        t.editor.apply(change).unwrap();
        t.go(9);
        assert!(["On twos", "On threes", "Hold"].iter().all(|name| t.texts.iter().any(|x| x.0 == **name)), "{:?}", t.texts);
        let markers = |t: &Test| t.editor.scene().nodes[&hold].keys.get(cmd::HOLD_FOR).map_or(vec![], |k| k.iter().map(|k| (k.frame, k.value)).collect::<Vec<_>>());
        // They are keyframes, so they move, copy and go like those.
        t.drag(t.at(20, 3), t.at(12, 3), NONE);
        assert_eq!(markers(&t), [(4, 2.0), (12, 3.0)]);
        t.click(t.at(4, 3), NONE);
        t.key(NONE, Key::X);
        assert_eq!(markers(&t), [(12, 3.0)]);
        // Without any, everything is as before the first one.
        t.click(t.at(12, 3), NONE);
        t.key(NONE, Key::X);
        assert!(markers(&t).is_empty() && t.editor.scene().nodes[&hold].params.is_empty());
    }

    #[test]
    fn a_new_hold_starts_on_twos_and_new_drawings_go_where_they_show() {
        let mut t = Test::new();
        t.editor.set_catalog(std::sync::Arc::new(t.compiler.registry().catalog()));
        t.go(5);
        t.add("Hold");
        let scene = t.editor.scene();
        let hold = scene.nodes.iter().find(|(_, n)| n.kind == cmd::HOLD).unwrap().0;
        let key = &scene.nodes[hold].keys[cmd::HOLD_FOR][0];
        assert_eq!((scene.effect_at(hold, 5).unwrap().frame, key.value, key.ease), (key.frame, 2.0, Ease::Hold));
        // Frame 8 shows frame 7.
        t.selected = None;
        t.go(8);
        t.add("Drawing");
        let layer = t.selected.clone().unwrap();
        let scene = t.editor.scene();
        assert_eq!(scene.blocks[&scene.layers[&layer].blocks[0]].start, 7);
    }

    #[test]
    fn stretches_go_from_marker_to_marker() {
        let mut node = Node::new(cmd::HOLD);
        node.keys.insert("frames".into(), [(2, 2.0), (6, 3.0)].map(|(f, v)| Keyframe::number(f, v, Ease::Hold)).to_vec());
        let all = |node: &Node, block: Option<&Block>| stretches::stretches(node, "frames", 1.0, block, 20).into_iter().map(|s| (s.from, s.until, s.value, s.marker)).collect::<Vec<_>>();
        assert_eq!(all(&node, None), [(0, 2, 1.0, false), (2, 6, 2.0, true), (6, 20, 3.0, true)]);
        let mut block = Block::new(Id::new("n"), 10, 5);
        assert_eq!(all(&node, Some(&block)), [(10, 12, 1.0, false), (12, 15, 2.0, true)]);
        (block.looping, block.visible_length) = (true, 8);
        assert_eq!(all(&node, Some(&block)), [(10, 12, 1.0, false), (12, 15, 2.0, true), (15, 17, 1.0, false), (17, 18, 2.0, true)]);
    }

    #[test]
    fn onion_skin_markers_and_layers_are_picked_on_the_timeline() {
        let mut t = Test::new();
        t.player.seek(20);
        t.timeline.onion.on = true;
        t.frame(vec![], NONE);
        let fixed = |t: &Test, frame: i32| pos2(t.at(frame, 0).x, marks::LANE / 2.0);
        let relative = |t: &Test, frame: i32| pos2(t.at(frame, 0).x, marks::LANE * 1.5);
        let distances = |t: &Test| t.timeline.onion.relative.iter().map(|m| m.at).collect::<Vec<_>>();
        let frames = |t: &Test| t.editor.scene().info.onion_markers().iter().map(|m| m.at).collect::<Vec<_>>();
        assert_eq!(distances(&t), [-2, -1, 1]);
        for frame in [19, 25, 20] {
            t.click(relative(&t, frame), NONE);
        }
        assert_eq!(distances(&t), [-2, 1, 5]);
        // The current frame can have a fixed marker.
        for frame in [3, 40, 20, 3] {
            t.click(fixed(&t, frame), NONE);
        }
        assert_eq!((frames(&t), distances(&t), t.player.frame()), (vec![20, 40], vec![-2, 1, 5], 20));

        // Dragging over markers changes none.
        t.drag(relative(&t, 25), relative(&t, 30), NONE);
        t.drag(fixed(&t, 40), fixed(&t, 30), NONE);
        t.drag(fixed(&t, 20), fixed(&t, 24), NONE);
        assert_eq!((frames(&t), distances(&t), t.player.frame()), (vec![20, 40], vec![-2, 1, 5], 20));
        // The handle moves the playhead, and takes only relative markers along.
        t.drag(relative(&t, 20), relative(&t, 10), NONE);
        assert_eq!((frames(&t), distances(&t), t.player.frame()), (vec![20, 40], vec![-2, 1, 5], 10));
        t.click(relative(&t, 15), NONE);
        assert_eq!(distances(&t), [-2, 1]);

        // Double-clicking the handle turns it off and on, and keeps the markers.
        let twice = |t: &mut Test, at: Pos2| {
            let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: NONE };
            t.frame(vec![Event::PointerMoved(at)], NONE);
            for pressed in [true, false, true, false] {
                t.frame(vec![press(pressed)], NONE);
            }
            t.time += 1.0;
            t.frame(vec![], NONE);
        };
        let handle = relative(&t, 10);
        twice(&mut t, handle);
        assert!(!t.timeline.onion.on);
        // The row stays, and clicking a marker turns the onion skin on without removing it.
        t.click(fixed(&t, 40), NONE);
        assert_eq!((t.timeline.onion.on, frames(&t), distances(&t)), (true, vec![20, 40], vec![-2, 1]));
        twice(&mut t, handle);
        twice(&mut t, handle);
        assert_eq!((t.timeline.onion.on, frames(&t), distances(&t)), (true, vec![20, 40], vec![-2, 1]));

        // Fixed markers are part of the scene.
        t.click(fixed(&t, 40), NONE);
        t.editor.undo();
        assert_eq!(frames(&t), [20, 40]);

        // The button at the end of a name.
        let button = |t: &Test, row: usize| pos2(NAMES - 14.0, t.name(row).y);
        t.click(button(&t, 1), NONE);
        let on = |t: &Test| layers(t.editor.scene()).iter().map(|l| t.editor.scene().layers[*l].onion_skin).collect::<Vec<_>>();
        assert_eq!((on(&t), t.selected.clone()), (vec![true, false, true], None));
        t.click(button(&t, 1), NONE);
        assert_eq!(on(&t), [true; 3]);
        t.timeline.shows.layer_onion = false;
        t.click(button(&t, 1), NONE);
        assert!(on(&t) == [true; 3] && t.selected.is_some());
    }

    #[test]
    fn the_corner_has_buttons_for_new_layers_and_groups() {
        let mut t = Test::new();
        t.click(t.name(1), NONE);
        let selected = t.selected.clone();
        for (x, what) in [(NAMES - 38.0, NewRow::Layer), (NAMES - 15.0, NewRow::Group)] {
            t.click(pos2(x, marks::MARKERS + RULER / 2.0), NONE);
            assert_eq!(t.new.take(), Some((what, selected.clone())));
        }
    }

    #[test]
    fn rows_can_be_moved_renamed_and_deleted() {
        let mut t = Test::new();
        t.drag(t.name(0), t.name(2) + vec2(0.0, 8.0), NONE);
        assert_eq!(t.rows(), "b 4-10, c 4-10, a 4-10");
        t.click(t.name(0), NONE);
        t.add("group");
        assert_eq!(t.rows(), "group, b 4-10, c 4-10, a 4-10");
        t.drag(t.name(2), t.name(0), NONE);
        assert_eq!(t.rows(), "group, >c 4-10, b 4-10, a 4-10");
        t.click(t.name(1), NONE);
        t.key(NONE, Key::F2);
        t.frame(vec![Event::Text("leg".into())], NONE);
        t.key(NONE, Key::Enter);
        assert_eq!(t.rows(), "group, >leg 4-10, b 4-10, a 4-10");
        // The name was clicked, so this deletes the layer.
        t.click(t.name(2), NONE);
        t.key(NONE, Key::X);
        assert_eq!(t.rows(), "group, >leg 4-10, a 4-10");
        t.click(t.name(0), NONE);
        t.key(NONE, Key::X);
        assert_eq!(t.rows(), "a 4-10");
        // Escape leaves everything as it was.
        let before = t.editor.scene().clone();
        let (from, to) = (t.at(6, 0), t.at(16, 0));
        t.frame(vec![Event::PointerMoved(from)], NONE);
        t.frame(vec![Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: NONE }], NONE);
        t.frame(vec![Event::PointerMoved(to)], NONE);
        t.key(NONE, Key::Escape);
        t.frame(vec![Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: NONE }], NONE);
        assert_eq!(*t.editor.scene(), before);
    }
}
