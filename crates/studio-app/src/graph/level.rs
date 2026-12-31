//! What the graph view shows of one group: its rows, its nodes, the wires
//! between them, and where they are.

use crate::layout;
use std::collections::{BTreeMap, HashSet};
use studio_compiler::{NodeType, Registry, Role, Setting, ValueType};
use studio_model::{Effect, Id, Node, Scene, Tag, commands as cmd};

/// Sizes in graph units, which are points when not zoomed.
pub const WIDTH: f32 = 164.0;
pub const HEADER: f32 = 24.0;
pub const ROW: f32 = 22.0;
/// The height of the part with the sockets, for one wire, and for each more.
const SOCKETS: f32 = 26.0;
const SLOT: f32 = 13.0;
/// The height of an input of a composite, which has a row of its own.
pub const INPUT: f32 = 21.0;
const BOTTOM: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A drawing, or a node that makes an image.
    Source,
    /// A node that changes its input.
    Effect,
    Group,
    /// Puts its inputs on top of each other.
    Composite,
    /// Makes values and no image.
    Value,
    /// What the group shows. It has one input.
    Output,
    /// Something in another group that is connected to something here.
    Outside,
}

/// The settings of an item, and the node they belong to.
pub struct Settings<'a> {
    pub id: &'a Id,
    pub node: &'a Node,
    pub list: &'a [Setting],
    /// Where the node is in its animation, if it is active on this frame.
    pub now: Option<Effect<'a>>,
}

/// An input or an output for a value, not counting the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Port {
    pub name: &'static str,
    /// Empty if it belongs to a setting, which shows its own name.
    pub label: &'static str,
    pub kind: ValueType,
    /// How far down it is.
    pub down: f32,
}

/// How to show a level.
#[derive(Clone, Copy)]
pub struct Options<'a> {
    pub collapsed: &'a HashSet<Id>,
    /// Arrange everything automatically, wherever it was put.
    pub organize: bool,
    /// Leave out what shows nothing on this frame.
    pub hide_inactive: bool,
}

pub struct Item<'a> {
    /// The output has the ID of the group being shown.
    pub id: &'a Id,
    pub kind: Kind,
    pub title: String,
    /// A short description, or an empty string.
    pub note: String,
    /// The name of the layer that decides when it is active, if it is on one.
    pub layer: Option<&'a str>,
    /// Whether it does something on this frame.
    pub active: bool,
    pub settings: Option<Settings<'a>>,
    /// Whether it works on frames without a block, if it can be told to.
    pub always: Option<bool>,
    /// Whether it has an input and an output for the picture.
    pub takes_input: bool,
    pub makes_image: bool,
    /// The links with the picture that end here, from front to back.
    pub links: Vec<usize>,
    /// Inputs for values. The ones of settings are last.
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    /// What is tagged stays on the timeline while this group is closed there.
    pub tag: Option<Tag>,
    /// Whether its type isn't installed.
    pub missing: bool,
    /// The group that opens when looking inside.
    pub inside: Option<&'a Id>,
    pub at: [f32; 2],
    /// Where it belongs, if it is still on its way there.
    pub home: [f32; 2],
    pub size: [f32; 2],
    pub collapsed: bool,
}

/// A wire between two items.
#[derive(Debug, PartialEq)]
pub struct Link<'a> {
    pub from: usize,
    pub to: usize,
    pub wire: &'a Id,
    pub automatic: bool,
    /// Whether an end is somewhere inside the item, not the item itself.
    pub crossing: bool,
    /// Whether it stands for a way through effects that are hidden.
    pub through: bool,
    /// The names of the output and the input, unless it carries the picture.
    pub value: Option<(&'a str, &'a str)>,
}

pub struct Level<'a> {
    pub group: &'a Id,
    /// The output is the first item, and things outside are the last ones.
    pub items: Vec<Item<'a>>,
    pub links: Vec<Link<'a>>,
    /// Whether this group is on the timeline, not the inside of a drawing.
    pub has_rows: bool,
    /// Whether someone has placed something by hand.
    pub placed: bool,
    /// Whether everything has a place of its own.
    pub all_placed: bool,
    /// How many items are left out.
    pub hidden: usize,
}

/// The block that stands for a layer: the active one, or else the last one
/// before this frame, or else the first.
fn shown_block<'a>(scene: &'a Scene, layer: &Id, frame: i32) -> Option<(&'a studio_model::Block, bool)> {
    if let Some(active) = scene.active_block(layer, frame) {
        return Some((active.block, true));
    }
    let blocks = scene.layers.get(layer)?.blocks.iter().filter_map(|b| scene.blocks.get(b));
    let block = blocks.min_by_key(|b| if b.start <= frame { (0, i64::from(frame) - i64::from(b.start)) } else { (1, i64::from(b.start)) });
    block.map(|b| (&**b, false))
}

/// What stands for a layer on a frame: a node, or the group of a drawing.
pub fn shown<'a>(scene: &'a Scene, layer: &Id, frame: i32) -> Option<&'a Id> {
    shown_block(scene, layer, frame).map(|(block, _)| &block.places)
}

/// The group inside a row, if it can be opened.
pub fn inside<'a>(scene: &'a Scene, id: &Id, frame: i32) -> Option<&'a Id> {
    if let Some((id, _)) = scene.groups.get_key_value(id) {
        return Some(id);
    }
    let (block, _) = shown_block(scene, id, frame)?;
    scene.groups.get_key_value(&block.places).map(|(id, _)| id)
}

/// Whether a layer or group shows a drawing on a frame.
fn shows(scene: &Scene, id: &Id, frame: i32, depth: u32) -> bool {
    if let Some(group) = scene.groups.get(id).filter(|g| !g.rows.is_empty()) {
        return depth < 100 && group.rows.iter().any(|r| shows(scene, r, frame, depth + 1));
    }
    if let Some(layer) = scene.layer_of(id) {
        let here = scene.active_block(layer, frame).is_some_and(|a| a.block.places == *id);
        return here && (scene.nodes.contains_key(id) || scene.cel_at(layer, frame).is_some());
    }
    // What is only in the graph is always there.
    scene.nodes.contains_key(id) || scene.cel_at(id, frame).is_some() || scene.nodes_in(id).into_iter().any(|n| !cmd::is_composite(scene, n))
}

/// What a node is called: its own name, or else its type.
pub fn label(registry: &Registry, node: &Node) -> String {
    if let Some(name) = &node.name {
        return name.clone();
    }
    let plain = || node.kind.rsplit('.').next().unwrap_or(&node.kind).to_string();
    let name = registry.get(&node.kind, node.kind_version).map_or_else(plain, |t| t.label().to_string());
    // The second one of a type in a drawing, and so on.
    match node.number() {
        Some(n) => format!("{name} {n}"),
        None => name,
    }
}

impl<'a> Level<'a> {
    pub fn new(scene: &'a Scene, registry: &'a Registry, group: &'a Id, frame: i32, options: Options) -> Level<'a> {
        let has_rows = cmd::holds_rows(scene, group);
        let mut level = Level { group, items: vec![], links: vec![], has_rows, placed: false, all_placed: true, hidden: 0 };
        let Some(record) = scene.groups.get(group) else { return level };
        let blank = |id, kind, title: &str| Item {
            id,
            kind,
            title: title.to_string(),
            note: String::new(),
            layer: None,
            active: true,
            settings: None,
            always: None,
            takes_input: false,
            makes_image: kind != Kind::Output,
            links: vec![],
            inputs: vec![],
            outputs: vec![],
            tag: None,
            missing: false,
            inside: None,
            at: [0.0; 2],
            home: [0.0; 2],
            size: [WIDTH, 0.0],
            collapsed: options.collapsed.contains(id),
        };
        // The parts of a drawing follow the block that shows it.
        let inner = scene.placed_with(group).and_then(|p| scene.layer_of(p)).filter(|_| !has_rows);
        let type_of = |node: &Node| registry.get(&node.kind, node.kind_version);
        level.items.push(Item { takes_input: true, ..blank(group, Kind::Output, "Output") });
        for id in cmd::members(scene, group) {
            // Whatever is on a layer has a node of its own here.
            let on = scene.layer_of(id);
            let layer = on.map(|l| &*scene.layers[l].name);
            let active = on.is_none_or(|_| scene.active_place(id, frame).is_some());
            let item = if let Some(group) = scene.groups.get(id).filter(|_| on.is_some()) {
                let empty = active && on.is_some_and(|l| scene.cel_at(l, frame).is_none());
                Item { note: if empty { "No drawing on this frame" } else { "Drawing" }.into(), inside: Some(id), ..blank(id, Kind::Source, &group.name) }
            } else if let Some(group) = scene.groups.get(id) {
                let count = cmd::members(scene, id).into_iter().filter(|n| !cmd::is_composite(scene, n)).count();
                let drawing = cmd::is_free(scene, id) && scene.drawing_of(id).is_some();
                let note = if drawing { "Drawing, not on the timeline".into() } else { format!("Group of {count}") };
                Item { note, inside: Some(id), ..blank(id, Kind::Group, &group.name) }
            } else if let Some(node) = scene.nodes.get(id) {
                let kind = type_of(node);
                let source = node.drawing.is_some() || kind.is_some_and(|t| t.role() == Role::Source);
                let idle = has_rows && node.always_active == Some(false);
                // It shows the drawings of the Brush that it gets this from.
                let timed = || scene.wires.values().any(|w| w.to == *id && [studio_model::TIMING, cmd::STROKES].contains(&&*w.socket));
                let lost = node.own.is_some() && node.drawing.is_none() && node.draws() && !timed();
                let note = if kind.is_none() { "Not installed" } else if lost { "Not connected to a Brush" } else if idle { "Not on the timeline" } else { "" };
                let now = if has_rows { scene.effect_at(id, frame) } else { inner.and_then(|layer| scene.effect_inside(layer, id, frame)) };
                let settings = kind.map(|t: &dyn NodeType| Settings { id, node, list: t.settings(), now });
                let look = match kind.map(|t| t.role()) {
                    Some(Role::Composite) => Kind::Composite,
                    Some(Role::Value) => Kind::Value,
                    _ if source => Kind::Source,
                    _ => Kind::Effect,
                };
                Item { note: note.into(), missing: kind.is_none(), settings, takes_input: !source && look != Kind::Value, makes_image: look != Kind::Value, ..blank(id, look, &label(registry, node)) }
            } else {
                continue;
            };
            let mut outputs: Vec<Port> = vec![];
            if item.inside.is_some() && cmd::gives_timing(scene, id) {
                outputs.push(Port { name: studio_model::TIMING, label: "Timing", kind: ValueType::Timing, down: 0.0 });
            }
            level.items.push(Item { layer, active, outputs, tag: scene.tag(id), ..item });
        }
        let gathers = record.nodes.iter().any(|n| scene.nodes.get(n).is_some_and(|n| scene.has_drawing_pegs(&n.kind)));
        for item in &mut level.items {
            let Some(kind) = item.settings.as_ref().and_then(|s| type_of(s.node)) else { continue };
            let port = |s: &studio_compiler::Socket| Port { name: s.name, label: s.label, kind: s.kind, down: 0.0 };
            item.inputs = kind.inputs().iter().map(port).collect();
            let settings = kind.settings().iter().filter_map(|s| Some(Port { name: s.name, label: "", kind: s.input.kind()?, down: 0.0 }));
            item.inputs.extend(settings);
            item.outputs = kind.outputs().iter().map(port).collect();
            // The pegs leave a composite with the picture. Only the one of a drawing
            // takes them.
            if item.kind == Kind::Composite {
                item.inputs.retain(|p| gathers || p.kind != ValueType::Pegs);
                item.outputs.retain(|p| p.kind != ValueType::Pegs);
            }
            if has_rows && matches!(item.kind, Kind::Effect | Kind::Source) {
                item.always = cmd::always_active(scene, item.id);
            }
        }
        level.connect(scene, registry, &blank);
        if options.hide_inactive && has_rows {
            level.hide(scene, frame);
        }
        level.measure();
        level.place(scene, record, options.organize);
        level
    }

    fn connect(&mut self, scene: &'a Scene, registry: &Registry, blank: &dyn Fn(&'a Id, Kind, &str) -> Item<'a>) {
        let mut index: BTreeMap<&Id, usize> = self.items.iter().enumerate().map(|(i, item)| (item.id, i)).collect();
        let mut parents: BTreeMap<&Id, &Id> = BTreeMap::new();
        for id in scene.groups.keys() {
            parents.extend(cmd::members(scene, id).into_iter().map(|inner| (inner, id)));
        }
        // The item that something is in, if any.
        let shown = |id: &Id, index: &BTreeMap<&Id, usize>| {
            let mut at = id;
            for _ in 0..=parents.len() {
                if let Some(i) = index.get(at) {
                    return Some(*i);
                }
                at = parents.get(at)?;
                // Anything further up holds this group.
                if at == self.group {
                    return None;
                }
            }
            None
        };
        let local = index.clone();
        let name = |id: &Id| match (scene.groups.get(id), scene.nodes.get(id)) {
            (Some(group), _) => group.name.clone(),
            (_, Some(node)) => label(registry, node),
            _ => String::new(),
        };
        let wires: BTreeMap<_, _> = scene.wires.iter().filter(|(_, w)| w.is_image()).map(|(id, w)| ((&w.from, &w.to), (id, w.automatic))).collect();
        let (mut links, mut outside) = (vec![], vec![]);
        let images = studio_model::order::inputs(scene).into_iter().flat_map(|(to, from)| from.into_iter().map(move |f| (to, f, None)));
        let values = scene.wires.iter().filter(|(_, w)| !w.is_image()).map(|(id, w)| (&w.to, &w.from, Some((id, w))));
        for (to, from, value) in images.chain(values) {
            {
                // What this group's output feeds is not shown in it.
                let source = if from == self.group { None } else { shown(from, &local) };
                let target = shown(to, &local);
                if source.is_none() && target.is_none() || source == target || from == self.group {
                    continue;
                }
                let found = value.map(|(id, _)| (id, false));
                let Some((wire, automatic)) = found.or_else(|| wires.get(&(from, to)).copied()) else { continue };
                let mut place = |id: &'a Id, found: Option<usize>| {
                    let next = self.items.len() + outside.len();
                    found.unwrap_or_else(|| *index.entry(id).or_insert_with(|| {
                        outside.push(id);
                        next
                    }))
                };
                let (a, b) = (place(from, source), place(to, target));
                // Pegs have a place of their own on the outside of a drawing.
                let pegs = value.is_some_and(|(_, w)| w.output == cmd::PEGS) && source.is_some();
                let whole = (local.contains_key(from) || pegs) && local.contains_key(to);
                links.push(Link { from: a, to: b, wire, automatic, crossing: !whole, through: false, value: value.map(|(_, w)| (&*w.output, &*w.socket)) });
            }
        }
        for id in outside {
            self.items.push(Item { note: "In another group".into(), ..blank(id, Kind::Outside, &name(id)) });
        }
        for (i, link) in links.iter().enumerate().filter(|(_, l)| l.value.is_none()) {
            self.items[link.to].links.push(i);
        }
        self.links = links;
    }

    /// Leaves out what shows nothing on this frame. An effect that isn't active
    /// lets its input through, so its wires are joined.
    fn hide(&mut self, scene: &Scene, frame: i32) {
        let main = cmd::composite(scene, self.group);
        let mut lit: Vec<Option<bool>> = vec![None; self.items.len()];
        fn light(i: usize, level: &Level, scene: &Scene, frame: i32, lit: &mut Vec<Option<bool>>) -> bool {
            if let Some(known) = lit[i] {
                return known;
            }
            // Also ends the search in a loop.
            lit[i] = Some(false);
            let item = &level.items[i];
            let on = match item.kind {
                Kind::Output | Kind::Outside | Kind::Value => true,
                Kind::Source | Kind::Group => shows(scene, item.id, frame, 0),
                // Something without an input still has to be connected.
                Kind::Effect | Kind::Composite if item.links.is_empty() => {
                    item.active
                }
                Kind::Effect | Kind::Composite => {
                    let inputs: Vec<usize> = item.links.iter().map(|l| level.links[*l].from).collect();
                    inputs.into_iter().any(|i| light(i, level, scene, frame, lit))
                }
            };
            lit[i] = Some(on);
            on
        }
        let lit: Vec<bool> = (0..self.items.len()).map(|i| light(i, self, scene, frame, &mut lit)).collect();
        let passes = |i: usize| {
            let item = &self.items[i];
            lit[i] && item.kind == Kind::Effect && !item.active
        };
        let keep: Vec<bool> = (0..self.items.len()).map(|i| main.as_ref() == Some(self.items[i].id) || lit[i] && !passes(i)).collect();
        let mut links = vec![];
        for link in self.links.iter().filter(|l| keep[l.to]) {
            if link.value.is_some() {
                if keep[link.from] {
                    links.push(Link { ..*link });
                }
                continue;
            }
            let (mut from, mut through) = (link.from, false);
            // Each step goes to an item before, so this ends.
            for _ in 0..self.items.len() {
                let links = &self.items[from].links;
                let open = |l: &&usize| lit[self.links[**l].from];
                let Some(before) = links.iter().find(open).or(links.first()).filter(|_| !keep[from] && passes(from)) else { break };
                (from, through) = (self.links[*before].from, true);
            }
            // It may already get there through an effect that is active.
            let twice = through && self.links.iter().any(|l| l.to == link.to && l.value.is_none() && keep[l.from] && (l.from == from || self.items[l.from].links.iter().any(|i| self.links[*i].from == from)));
            if keep[from] && !twice {
                links.push(Link { from, through, ..*link });
            }
        }
        // Things in other groups only matter if they are connected to something.
        let used = |i: usize| self.items[i].kind != Kind::Outside || links.iter().any(|l| l.from == i || l.to == i);
        let keep: Vec<bool> = (0..keep.len()).map(|i| keep[i] && used(i)).collect();
        self.hidden = keep.iter().filter(|k| !**k).count();
        let mut next = 0;
        let count = |k: &bool| {
            next += usize::from(*k);
            next - usize::from(*k)
        };
        let index: Vec<usize> = keep.iter().map(count).collect();
        let mut kept = keep.iter();
        self.items.retain(|_| *kept.next().expect("one for each item"));
        self.items.iter_mut().for_each(|i| i.links.clear());
        for (i, link) in links.iter_mut().enumerate() {
            (link.from, link.to) = (index[link.from], index[link.to]);
            if link.value.is_none() {
                self.items[link.to].links.push(i);
            }
        }
        self.links = links;
    }

    fn measure(&mut self) {
        for item in &mut self.items {
            let rows = item.settings.as_ref().map_or(0, |s| s.list.len()) + usize::from(item.always.is_some());
            let image = item.takes_input || item.makes_image;
            let sockets = match item.links.len() {
                _ if !image => BOTTOM,
                n if item.kind == Kind::Composite => SOCKETS + n as f32 * INPUT,
                n => SOCKETS + n.saturating_sub(1) as f32 * SLOT,
            };
            // Outputs, then inputs, then settings, each on a row.
            let mut down = HEADER + sockets;
            let own = item.inputs.iter().filter(|p| !p.label.is_empty()).count();
            for port in item.outputs.iter_mut().chain(&mut item.inputs[..own]) {
                port.down = down + ROW / 2.0;
                down += ROW;
            }
            for port in &mut item.inputs[own..] {
                let list = item.settings.as_ref().map_or(&[][..], |s| s.list);
                let row = list.iter().position(|s| s.name == port.name).unwrap_or(0);
                port.down = down + (row as f32 + 0.5) * ROW;
            }
            let more = rows + own + item.outputs.len();
            item.size[1] = if item.collapsed {
                item.inputs.iter_mut().chain(&mut item.outputs).for_each(|p| p.down = HEADER / 2.0);
                HEADER
            } else {
                down + rows as f32 * ROW + if more > 0 { BOTTOM } else { 0.0 }
            };
        }
    }

    /// How many items belong to this group, not counting the ones outside.
    pub fn own(&self) -> usize {
        self.items.iter().take_while(|i| i.kind != Kind::Outside).count()
    }

    fn place(&mut self, scene: &Scene, record: &studio_model::Group, organize: bool) {
        let own = self.own();
        if organize {
            // Nothing needs to be stored, so it counts as done.
            self.arrange();
            return self.place_outside(own);
        }
        let stored = |id: &Id| {
            let group = scene.groups.get(id).map(|g| g.position);
            group.or_else(|| scene.nodes.get(id).map(|n| n.position)).flatten()
        };
        let known: Vec<Option<[f32; 2]>> =
            (0..own).map(|i| if i == 0 { record.output_position } else { stored(self.items[i].id) }).collect();
        self.placed = known.iter().any(Option::is_some);
        self.all_placed = known.iter().all(Option::is_some);
        if !self.placed {
            self.arrange();
        } else {
            // New things go near what they feed, below anything already there.
            let mut taken = vec![];
            for (item, at) in self.items.iter_mut().zip(&known) {
                if let Some(at) = at {
                    item.at = *at;
                    taken.push((*at, item.size));
                }
            }
            // The output is last, since it goes after everything else.
            for i in (1..own).chain([0]).filter(|i| known[*i].is_none()) {
                let near = self.links.iter().find(|l| l.from == i && l.to < own && known[l.to].is_some());
                let feeding = self.links.iter().filter(|l| l.to == i && l.from < own && known[l.from].is_some());
                let feeding: Vec<[f32; 2]> = feeding.map(|l| self.items[l.from].at).collect();
                let step = WIDTH + layout::GAP[0];
                let at = match near {
                    None if i > 0 && !feeding.is_empty() => {
                        let x = feeding.iter().map(|p| p[0] + step).fold(f32::MIN, f32::max);
                        [x, feeding.iter().map(|p| p[1]).sum::<f32>() / feeding.len() as f32]
                    }
                    _ if i == 0 => [taken.iter().map(|t| t.0[0] + step).fold(f32::MIN, f32::max), taken[0].0[1]],
                    Some(l) => [self.items[l.to].at[0] - step, self.items[l.to].at[1]],
                    None => [self.items[0].at[0] - step, self.items[0].at[1]],
                };
                self.items[i].at = layout::free_place(at, self.items[i].size, &taken);
                taken.push((self.items[i].at, self.items[i].size));
            }
        }
        self.place_outside(own);
        self.items.iter_mut().for_each(|i| i.home = i.at);
    }

    /// Things outside go to the left or right of everything else.
    fn place_outside(&mut self, own: usize) {
        let left = self.items[..own].iter().map(|i| i.at[0]).fold(f32::MAX, f32::min) - WIDTH - layout::GAP[0];
        let right = self.items[..own].iter().map(|i| i.at[0]).fold(f32::MIN, f32::max) + WIDTH + layout::GAP[0];
        let mut taken = vec![];
        for i in own..self.items.len() {
            let Some(link) = self.links.iter().find(|l| l.from == i || l.to == i) else { continue };
            let (x, beside) = if link.from == i { (left, link.to) } else { (right, link.from) };
            let at = layout::free_place([x, self.items[beside].at[1]], self.items[i].size, &taken);
            self.items[i].at = at;
            taken.push((at, self.items[i].size));
        }
    }

    /// Lays out this group's own items automatically.
    fn arrange(&mut self) {
        let own = self.own();
        let sizes: Vec<_> = self.items[..own].iter().map(|i| i.size).collect();
        let inputs: Vec<Vec<usize>> = self.items[..own]
            .iter()
            .map(|item| {
                let values = self.links.iter().filter(|l| l.value.is_some() && self.items[l.to].id == item.id).map(|l| l.from);
                let mut from: Vec<usize> = item.links.iter().map(|l| self.links[*l].from).chain(values).filter(|f| *f < own).collect();
                let mut seen = HashSet::new();
                from.retain(|f| seen.insert(*f));
                from
            })
            .collect();
        for (item, at) in self.items.iter_mut().zip(layout::arrange(&sizes, &inputs, 0)) {
            item.at = at;
        }
    }

    /// Where a link starts.
    pub fn start(&self, item: usize) -> [f32; 2] {
        let i = &self.items[item];
        [i.at[0] + i.size[0], i.at[1] + if i.collapsed { HEADER / 2.0 } else { HEADER + SOCKETS / 2.0 }]
    }
    /// Where a link ends, by its place among the links to that item.
    pub fn end(&self, item: usize, slot: usize) -> [f32; 2] {
        let i = &self.items[item];
        let down = match i.kind {
            _ if i.collapsed => HEADER / 2.0,
            Kind::Composite if !i.links.is_empty() => HEADER + SOCKETS + (slot as f32 + 0.5) * INPUT,
            _ => HEADER + SOCKETS / 2.0 + slot as f32 * SLOT,
        };
        [i.at[0], i.at[1] + down]
    }
    /// Which gap between the inputs of a composite a height is nearest to, where
    /// 0 is in front of all of them. `None` outside the rows of the inputs.
    pub fn gap(&self, item: usize, y: f32, anywhere: bool) -> Option<usize> {
        let i = &self.items[item];
        let count = i.links.len();
        if i.kind != Kind::Composite || i.collapsed || count == 0 {
            return None;
        }
        let row = (y - i.at[1] - HEADER - SOCKETS) / INPUT;
        (anywhere || (-0.3..=count as f32 + 0.3).contains(&row)).then(|| (row.round().max(0.0) as usize).min(count))
    }
    pub fn ends(&self, link: usize) -> ([f32; 2], [f32; 2]) {
        let l = &self.links[link];
        if let Some((output, socket)) = l.value {
            // Seeing a picture is a value, but it comes from the usual output, and
            // so do the pegs of a drawing.
            let start = self.items[l.from].outputs.iter().find(|p| p.name == output).map_or(self.start(l.from), |p| self.port(l.from, p, true));
            let end = self.items[l.to].inputs.iter().find(|p| p.name == socket).map_or(self.end(l.to, 0), |p| self.port(l.to, p, false));
            return (start, end);
        }
        let slot = self.items[l.to].links.iter().position(|i| *i == link).unwrap_or(0);
        (self.start(l.from), self.end(l.to, slot))
    }
    /// Where an input or output for a value is.
    pub fn port(&self, item: usize, port: &Port, out: bool) -> [f32; 2] {
        let i = &self.items[item];
        [i.at[0] + if out { i.size[0] } else { 0.0 }, i.at[1] + port.down]
    }
    /// What a link carries.
    pub fn carries(&self, link: &Link) -> ValueType {
        let Some((output, _)) = link.value else { return ValueType::Image };
        self.items[link.from].outputs.iter().find(|p| p.name == output).map_or(if output == cmd::PEGS { ValueType::Pegs } else { ValueType::Image }, |p| p.kind)
    }
    /// The settings start below the sockets.
    pub fn settings_top(&self, item: usize) -> f32 {
        let i = &self.items[item];
        let rows = i.settings.as_ref().map_or(0, |s| s.list.len()) + usize::from(i.always.is_some());
        i.at[1] + i.size[1] - BOTTOM - rows as f32 * ROW
    }

    /// Where everything is now, to keep it there.
    pub fn places(&self) -> (Vec<(Id, [f32; 2])>, [f32; 2]) {
        let items = self.items[1..self.own()].iter().map(|i| (i.id.clone(), i.home)).collect();
        (items, self.items[0].home)
    }

    pub fn find(&self, id: &Id) -> Option<usize> {
        self.items[..self.own()].iter().position(|i| i.id == id)
    }

    /// Whether an image already goes from one item to another, directly or not.
    pub fn feeds(&self, from: usize, to: usize) -> bool {
        let mut seen = vec![false; self.items.len()];
        let mut stack = vec![from];
        while let Some(i) = stack.pop() {
            if i == to {
                return true;
            }
            if !std::mem::replace(&mut seen[i], true) {
                stack.extend(self.links.iter().filter(|l| l.from == i).map(|l| l.to));
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Editor, Transaction};

    fn run<T>(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<(Transaction, T), cmd::Refused>) -> T {
        let (t, id) = f(e.scene()).unwrap();
        e.apply(t).unwrap();
        id
    }

    /// Titles of what each item gets, in order.
    fn feeds(level: &Level) -> Vec<String> {
        // Drawings go by the name of their layer here, and so do effects.
        let title = |i: usize| level.items[i].layer.map_or(level.items[i].title.clone(), String::from);
        let from = |i: &Item| i.links.iter().map(|l| title(level.links[*l].from)).collect::<Vec<_>>().join(", ");
        level.items.iter().filter(|i| !i.links.is_empty()).map(|i| format!("{}: {}", i.layer.unwrap_or(&i.title), from(i))).collect()
    }

    #[test]
    fn a_level_shows_its_own_nodes_and_where_wires_leave_it() {
        let registry = Registry::builtin();
        let mut e = Editor::new(Scene::new("Shot", 48));
        let [c, b, a] = ["c", "b", "a"].map(|n| run(&mut e, |s| cmd::add_drawing_layer(s, &Id::root(), n, 4)));
        let root = Id::root();
        let look = |scene: &Scene, id: &Id| {
            let scene = scene.clone();
            let id = scene.groups.get_key_value(id).unwrap().0.clone();
            let level = Level::new(&scene, &registry, &id, 4, Options { collapsed: &HashSet::new(), organize: false, hide_inactive: false });
            (feeds(&level), level.items.iter().map(|i| (i.layer.unwrap_or(&i.title).to_string(), i.at)).collect::<BTreeMap<_, _>>(), level.placed)
        };
        let fade = run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new("core.opacity"), [0.0, 500.0]));
        e.apply(cmd::reset_positions(e.scene(), &root).unwrap()).unwrap();
        e.apply(cmd::connect(e.scene(), &b, &fade, "image")).unwrap();
        let (wires, at, placed) = look(e.scene(), &root);
        assert_eq!(wires, ["Output: Composite", "Composite: a, Opacity, c", "Opacity: b"]);
        assert!(!placed && at["b"][0] < at["Opacity"][0] && at["Opacity"][0] < at["Composite"][0] && at["Composite"][0] < at["Output"][0] && at["b"][1] < at["c"][1]);

        // One of the wires that leave this group stays outside its output.
        let body = run(&mut e, |s| cmd::group_items(s, &[a.clone(), b.clone()], "body"));
        assert_eq!(look(e.scene(), &root).0, ["Output: Composite", "Composite: body, Opacity, c", "Opacity: body"]);
        let (wires, at, _) = look(e.scene(), &body);
        assert_eq!(wires, ["Output: Composite", "Composite: a", "Opacity: b"]);
        assert!(at["Opacity"][0] > at["Output"][0]);

        let drawing = inside(e.scene(), &a, 30).unwrap().clone();
        assert_eq!(cmd::parent(e.scene(), &drawing), Some(body.clone()));
        assert_eq!(look(e.scene(), &drawing).0, ["Output: Composite", "Composite: Brush, Sketch, Fill"]);
        assert_eq!(inside(e.scene(), &body, 0), Some(&body));

        // Once something is placed, new things get a free place near it.
        run(&mut e, |s| Ok((cmd::set_positions(s, &[(body.clone(), [0.0; 2]), (s.placed_on(&c)[0].clone(), [0.0, 90.0]), (fade, [250.0, 90.0]), (cmd::composite(s, &root).unwrap(), [500.0, 0.0])], Some((&root, [800.0, 0.0])))?, ())));
        run(&mut e, |s| cmd::add_drawing_layer(s, &root, "new", 4));
        let (_, at, placed) = look(e.scene(), &root);
        assert!(placed && at["body"] == [0.0; 2]);
        assert_eq!(at["new"], [500.0 - WIDTH - layout::GAP[0], 0.0]);
    }

    #[test]
    fn hiding_inactive_things_keeps_the_way_through() {
        let registry = Registry::builtin();
        let mut e = Editor::new(Scene::new("Shot", 48));
        let root = Id::root();
        // One drawing on frame 0 and one on frame 5, each with an effect.
        let [early, late] = [0, 5].map(|f| run(&mut e, |s| cmd::add_drawing_layer(s, &root, if f == 0 { "early" } else { "late" }, f)));
        let mut effects = vec![];
        for (name, input) in [("lean", &early), ("fade", &late)] {
            let layer = run(&mut e, |s| cmd::add_layer(s, &root, name));
            let block = run(&mut e, |s| cmd::add_effect(s, &layer, Node::new("core.opacity"), 0));
            e.apply(cmd::connect(e.scene(), input, &layer, "image")).unwrap();
            effects.push((layer, block));
        }
        // Lean starts later than the drawing it changes.
        e.apply(cmd::trim_start(e.scene(), &effects[0].1, 3).unwrap()).unwrap();
        run(&mut e, |s| cmd::add_graph_node(s, &root, Node::new("core.transform"), [0.0; 2]));
        let look = |frame: i32, hide_inactive: bool| {
            let scene = e.scene();
            let group = scene.groups.get_key_value(&root).unwrap().0;
            let level = Level::new(scene, &registry, group, frame, Options { collapsed: &HashSet::new(), organize: true, hide_inactive });
            assert!(!level.placed && level.all_placed);
            (feeds(&level), level.hidden, level.links.iter().filter(|l| l.through).count())
        };
        assert_eq!((look(0, false).0.len(), look(0, false).1), (4, 0));
        assert_eq!(look(0, true), (vec!["Output: Composite".into(), "Composite: early".into()], 3, 1));
        let five = look(5, true);
        assert_eq!((five.0.len(), five.1, five.2), (3, 2, 0));
        assert!(five.0.contains(&"fade: late".to_string()));
        assert_eq!(look(20, true).0, ["Output: Composite"]);
    }
}
