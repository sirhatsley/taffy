//! The graph view: every layer, group and node as a box, joined by wires. The
//! mouse and the shortcuts work as in Blender's node editor.

mod level;
mod targets;

use crate::controls::{KEYED, MOVING, Now, State, key_clicks, paint_icon, paint_state, state, state_hint};
use crate::layout;
use crate::fields;
use crate::picker::Picker;
use crate::search::{Answer, Entry, Search, new_node};
use crate::tags;
use crate::theme;
use crate::timeline::{DRAWING, NODE};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Modifiers, Painter, PointerButton, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
pub use level::{inside, label, shown};
pub use targets::{connect_to, targets};
use level::{HEADER, INPUT, Kind, Level, Options, Port, ROW, WIDTH};
use std::collections::HashSet;
use studio_compiler::{Input, NodeType, Registry, Role, Setting, Swatches, ValueType};
use studio_model::json::Value;
use studio_model::{Id, Node, Preset, Scene, Tag, Transaction, When, commands as cmd};

const ZOOM: std::ops::RangeInclusive<f32> = 0.15..=2.5;
/// How long things take to slide to a new place, in seconds.
const SLIDE: f32 = 0.15;
/// How close to a socket counts as on it, in points.
const REACH: f32 = 11.0;

const GROUP: Color32 = theme::GROUP;
const OUTPUT: Color32 = Color32::from_rgb(158, 82, 62);
const COMPOSITE: Color32 = Color32::from_rgb(52, 126, 138);
const PLAIN: Color32 = Color32::from_rgb(92, 92, 98);
const BODY: Color32 = Color32::from_rgb(49, 39, 46);
const BACK: Color32 = theme::BACK;
const WIRE: Color32 = Color32::from_rgb(190, 190, 198);
/// Wires that the program added by itself.
const AUTOMATIC: Color32 = Color32::from_rgb(122, 122, 130);
const VALUE: Color32 = Color32::from_rgb(98, 96, 140);
const BRIGHT: Color32 = Color32::from_rgb(255, 255, 255);
const CHOSEN: Color32 = theme::ACCENT;
const CUT: Color32 = Color32::from_rgb(240, 90, 80);

/// The color of sockets and wires for each kind of value.
fn color_of(kind: ValueType) -> Color32 {
    match kind {
        ValueType::Image => Color32::from_rgb(214, 196, 92),
        ValueType::Number => Color32::from_rgb(168, 168, 176),
        ValueType::Point => Color32::from_rgb(134, 128, 240),
        ValueType::Color => Color32::from_rgb(204, 120, 236),
        ValueType::Peg | ValueType::Pegs => Color32::from_rgb(255, 146, 72),
        ValueType::Shapes => Color32::from_rgb(64, 204, 178),
        ValueType::Transformation => Color32::from_rgb(255, 112, 128),
        ValueType::Timing => Color32::from_rgb(96, 190, 255),
        ValueType::Marks => Color32::from_rgb(150, 220, 120),
    }
}

/// What each shortcut does, for the list the user can open.
const SHORTCUTS: &[(&str, &str)] = &[
    ("Shift+A", "Add a layer or an effect"),
    ("Drag from a socket", "Connect. Drop on empty space to add and connect"),
    ("Drag off an input", "Disconnect, or connect to something else"),
    ("Ctrl+right drag", "Cut the wires you cross"),
    ("Drag an input of a composite", "Change what is in front. So do the arrows on it"),
    ("F", "Connect what is selected, through a composite if there are several"),
    ("G", "Move. Click to finish, Esc to cancel"),
    ("Drop on a wire", "Put an effect into that connection"),
    ("Shift+D", "Duplicate"),
    ("X or Delete", "Delete"),
    ("Ctrl+X", "Delete, and connect what was on each side"),
    ("M", "Bypass, or stop bypassing"),
    ("T", "Tag with the color used last, or take the tag away. Tagged things come first in menus, and stay on the timeline while their group is closed"),
    ("Ctrl+G", "Group"),
    ("Ctrl+Alt+G", "Ungroup"),
    ("Tab", "Look inside a group or drawing, or go back out"),
    ("O", "Organize"),
    ("H", "Collapse, or open again"),
    ("F2", "Rename"),
    ("A, Alt+A", "Select everything, or nothing"),
    ("B", "Select with a box"),
    ("L", "Select everything connected"),
    ("Home", "Show everything"),
    (".", "Show what is selected"),
    ("Middle drag, wheel", "Move the view, and zoom"),
];

/// Something the user asked for in the graph.
pub enum Action {
    Change(Result<Transaction, String>),
    /// Something on this layer was selected, or this group.
    Layer(Id),
    /// The node that was selected last is now this one, or none.
    Node(Option<Id>),
    /// Keep a group or a drawing as a preset.
    SavePreset(Id),
    /// The set of bypassed things changed.
    Bypass,
    Say(String),
}

/// What the mouse is doing.
enum Mode {
    Nothing,
    /// Moving the selected items from where the pointer started. With `held`
    /// the button is down. Otherwise a click ends it.
    Move { from: Pos2, held: bool },
    /// Pulling a wire out of an item's output, or its input if `back`. The wire
    /// that was picked up, if any, is not shown meanwhile.
    Wire { item: Id, back: bool, end: End, picked: Option<(Id, Id)> },
    /// Dragging an input of a composite to another place among the others. The
    /// second one is where the wire starts.
    Order { composite: Id, from: Id },
    /// Waiting for a box to start, after pressing B.
    BoxNext,
    /// The start is in graph units.
    Box { from: [f32; 2] },
    /// Points on the screen.
    Cut { path: Vec<Pos2> },
}

/// An input or an output.
#[derive(Clone, Copy, Debug, PartialEq)]
struct End {
    /// `None` for the picture.
    name: Option<&'static str>,
    kind: ValueType,
}

const PICTURE: End = End { name: None, kind: ValueType::Image };

impl End {
    fn of(port: &Port) -> End {
        End { name: Some(port.name), kind: port.kind }
    }
}

/// A switch on every effect, besides its own settings.
const ALWAYS: Setting = Setting::switch("always active", "Always active", true)
    .hint("Works on every frame. Turned off, it only works where the timeline has a block with it");

/// The list of things to add.
struct Adding {
    search: Search,
    at: [f32; 2],
    /// What to connect the new item to. True if the new item feeds it.
    wire: Option<(Id, bool, End)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Fit {
    All,
    Selected,
}

/// Something under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Out(usize, End),
    /// An input, and the link that ends at that place.
    In(usize, End, Option<usize>),
    /// The row of a composite's input, by its place from the front.
    Row(usize, usize),
    Body(usize),
}

/// Commands that have both a shortcut and a place in a menu.
#[derive(Clone, Copy, PartialEq)]
enum Command {
    Add,
    Connect,
    Move,
    Duplicate,
    Delete,
    DeleteReconnect,
    Bypass,
    /// Gives what has no tag the last color, or takes all tags away.
    Tag,
    Color(Option<Tag>),
    Group,
    Ungroup,
    Open,
    Leave,
    Organize,
    Collapse,
    Rename,
    All,
    None,
    Box,
    Linked,
    ShowAll,
    ShowSelected,
    SavePreset,
}

pub struct Graph {
    /// Always arrange everything automatically.
    pub organize: bool,
    /// Leave out what shows nothing on the current frame.
    pub hide_inactive: bool,
    /// The size of the page, for new nodes.
    pub page: [u32; 2],
    /// Whether this is only a preset.
    pub preset: bool,
    /// The rows that were opened, from the outside in.
    path: Vec<Id>,
    selected: HashSet<Id>,
    /// The item that was selected last.
    active: Option<Id>,
    /// The layer that the tools use, to notice when it changes.
    layer: Option<Id>,
    /// What that layer showed when it was last looked at.
    shown: Option<Id>,
    /// The last selected node that others know of.
    told: Option<Id>,
    pub bypassed: HashSet<Id>,
    collapsed: HashSet<Id>,
    /// The graph position in the middle of the panel.
    center: Vec2,
    zoom: f32,
    fit: Option<Fit>,
    mode: Mode,
    /// Ignore the mouse until its buttons are released.
    ignore: bool,
    adding: Option<Adding>,
    renaming: Option<(Id, String, bool)>,
    rect: Rect,
    /// Whether the pointer was over the graph, so that keys are for it.
    hovered: bool,
    /// Tab was pressed, and whether Ctrl was held.
    tab: Option<bool>,
    /// A key for the setting that is being dragged.
    drag: Option<Id>,
    /// A key that makes adding something and placing it one step.
    step: Option<Id>,
    /// Something from another panel, for the next time this is drawn.
    wanted: Option<Item>,
    /// The color for the T key.
    tag: Tag,
}

fn on_top(a: [f32; 2], b: Vec2) -> [f32; 2] {
    [a[0] + b.x, a[1] + b.y]
}

/// A name for a new layer that isn't used yet.
pub fn layer_name(scene: &Scene) -> String {
    let used = |name: &String| scene.layers.values().any(|l| l.name == *name);
    (1..).map(|n| format!("layer {n}")).find(|name| !used(name)).unwrap_or_default()
}

impl Graph {
    pub fn new() -> Graph {
        Graph {
            organize: false,
            hide_inactive: false,
            page: [1920, 1080],
            preset: false,
            path: vec![],
            selected: HashSet::new(),
            active: None,
            layer: None,
            shown: None,
            told: None,
            bypassed: HashSet::new(),
            collapsed: HashSet::new(),
            center: Vec2::ZERO,
            zoom: 1.0,
            fit: Some(Fit::All),
            mode: Mode::Nothing,
            ignore: false,
            adding: None,
            renaming: None,
            rect: Rect::NOTHING,
            hovered: false,
            tab: None,
            drag: None,
            step: None,
            wanted: None,
            tag: Default::default(),
        }
    }

    /// Selects a node that was picked somewhere else, and shows where it is.
    /// For a node inside a drawing, `layer` shows that drawing.
    pub fn show_node(&mut self, scene: &Scene, node: &Id, layer: Option<&Id>) {
        self.show(scene, node);
        self.told = Some(node.clone());
        self.layer = layer.or(scene.layer_of(node)).cloned().or(self.layer.take());
    }

    /// Whether the graph shows the inside of a drawing on a layer.
    pub fn is_inside(&self, scene: &Scene, layer: &Id) -> bool {
        self.path.iter().any(|id| scene.layer_of(id) == Some(layer))
    }

    /// Call when a row was clicked on the timeline, even if it was selected
    /// already. A node that was selected here then no longer is.
    pub fn picked(&mut self, scene: &Scene, row: &Id) {
        self.told = None;
        if self.is_inside(scene, row) {
            (self.selected, self.active) = (HashSet::new(), None);
        } else {
            self.layer = None;
        }
    }

    /// What is bypassed, with the layers where that goes for everything.
    pub fn bypassed_rows(&self, scene: &Scene) -> HashSet<Id> {
        let mut all = self.bypassed.clone();
        if !all.is_empty() {
            let whole = |layer: &&Id| {
                let on = scene.placed_on(layer);
                !on.is_empty() && on.iter().all(|id| self.bypassed.contains(*id))
            };
            all.extend(scene.layers.keys().filter(whole).cloned());
        }
        all
    }

    /// Adds something to the group that shows, or explains why it can't.
    pub fn want(&mut self, item: Item) {
        self.wanted = Some(item);
    }

    /// Whether plain keys belong to the graph now, instead of the drawing tools.
    pub fn has_keys(&self) -> bool {
        self.hovered || self.adding.is_some() || !matches!(self.mode, Mode::Nothing)
    }

    /// Tab normally moves between buttons, so it is taken out before that.
    pub fn take_tab(&mut self, input: &mut egui::RawInput) {
        input.events.retain(|event| {
            let egui::Event::Key { key: Key::Tab, pressed, modifiers, .. } = event else { return true };
            if *pressed {
                self.tab = Some(modifiers.command);
            }
            false
        });
    }

    /// Call when the graph isn't shown.
    pub fn hide(&mut self) {
        (self.selected, self.active, self.layer, self.shown, self.told) = (HashSet::new(), None, None, None, None);
        (self.hovered, self.tab, self.adding, self.renaming, self.mode) = (false, None, None, None, Mode::Nothing);
    }

    /// The group being shown. Leaves things that no longer exist.
    fn group<'a>(&mut self, scene: &'a Scene) -> Option<&'a Id> {
        let mut group = scene.groups.get_key_value(&Id::root())?.0;
        for (i, id) in self.path.iter().enumerate() {
            let next = scene.groups.get_key_value(id).map(|(id, _)| id).filter(|_| cmd::parent(scene, id).as_ref() == Some(group));
            let Some(next) = next else {
                self.path.truncate(i);
                self.look_at(None);
                break;
            };
            group = next;
        }
        Some(group)
    }

    /// Resets what belongs to one level.
    fn look_at(&mut self, item: Option<Id>) {
        self.selected = item.iter().cloned().collect();
        (self.active, self.fit, self.mode) = (item, Some(Fit::All), Mode::Nothing);
        (self.adding, self.renaming) = (None, None);
    }

    /// Goes to where something is, and selects it.
    fn show(&mut self, scene: &Scene, id: &Id) {
        self.go_to(scene, id);
        self.select(id.clone(), false);
    }

    /// Selects what a layer shows, or a group, when it was selected somewhere else.
    fn show_row(&mut self, scene: &Scene, row: &Id, frame: i32) {
        if !scene.layers.contains_key(row) {
            return self.show(scene, row);
        }
        match level::shown(scene, row, frame) {
            Some(id) => self.show(scene, id),
            None => {
                self.go_to(scene, row);
                (self.selected, self.active) = (HashSet::new(), None);
            }
        }
    }

    /// Follows a layer to what it shows on another frame, if what it showed
    /// before was selected or open.
    fn follow(&mut self, scene: &Scene, frame: i32) {
        let now = self.layer.as_ref().filter(|l| scene.layers.contains_key(*l)).and_then(|l| scene.active_block(l, frame)).map(|a| &a.block.places);
        let (Some(now), old) = (now, self.shown.clone()) else { return };
        if old.as_ref() == Some(now) {
            return;
        }
        self.shown = Some(now.clone());
        let Some(old) = old.filter(|old| scene.layer_of(old) == self.layer.as_ref()) else { return };
        if let Some(i) = self.path.iter().position(|p| *p == old).filter(|_| scene.groups.contains_key(now)) {
            // The same part of the other drawing.
            let part = |id: &Id| scene.nodes.get(id).map(|n| n.part());
            let active = self.active.as_ref().and_then(part);
            let same = scene.nodes_in(now).into_iter().find(|n| active.is_some() && part(n) == active).cloned();
            self.path.truncate(i);
            self.path.push(now.clone());
            if let Some(same) = &same {
                self.go_to(scene, same);
            }
            self.look_at(same);
        } else if self.active.as_ref() == Some(&old) && self.selected.len() == 1 && matches!(self.mode, Mode::Nothing) {
            self.select(now.clone(), false);
        }
    }

    fn go_to(&mut self, scene: &Scene, id: &Id) {
        let mut path = vec![];
        let mut at = cmd::parent(scene, id);
        while let Some(group) = at.filter(|g| *g != Id::root() && !path.contains(g)) {
            at = cmd::parent(scene, &group);
            path.insert(0, group);
        }
        if path != self.path {
            self.path = path;
            self.look_at(None);
        }
    }

    /// Shows what is inside a group.
    pub fn look_into(&mut self, scene: &Scene, group: &Id) {
        self.go_to(scene, group);
        self.enter(group);
    }

    pub fn enter(&mut self, id: &Id) {
        self.path.push(id.clone());
        self.look_at(None);
    }
    fn leave(&mut self) {
        if let Some(id) = self.path.pop() {
            self.look_at(Some(id));
        }
    }

    fn to_screen(&self, p: [f32; 2]) -> Pos2 {
        self.rect.center() + (Vec2::from(p) - self.center) * self.zoom
    }
    fn to_graph(&self, p: Pos2) -> [f32; 2] {
        ((p - self.rect.center()) / self.zoom + self.center).into()
    }

    fn select(&mut self, id: Id, more: bool) {
        if !more {
            self.selected.clear();
        }
        self.selected.insert(id.clone());
        self.active = Some(id);
    }

    pub fn ui(&mut self, ui: &mut Ui, look: Look, picker: &mut Picker) -> Vec<Action> {
        let Look { scene, swatches, frame, layer, hint } = look;
        let registry = swatches.registry();
        let mut actions = vec![];
        let mut commands = vec![];
        if self.layer.as_ref() != layer {
            self.layer = layer.cloned();
            if let Some(id) = layer {
                self.show_row(scene, id, frame);
                self.shown = level::shown(scene, id, frame).cloned();
            }
        }
        self.follow(scene, frame);
        let Some(group) = self.group(scene) else { return actions };
        self.bar(ui, scene, &mut commands, &mut actions);
        // The bar may have changed the level.
        let group = self.group(scene).unwrap_or(group);
        (self.rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        if !self.rect.is_positive() {
            return actions;
        }
        let options = Options { collapsed: &self.collapsed, organize: self.organize, hide_inactive: self.hide_inactive };
        let mut level = Level::new(scene, registry, group, frame, options);
        if level.hidden > 0 {
            let text = format!("{} hidden on this frame", level.hidden);
            let at = self.rect.right_bottom() - vec2(10.0, 8.0);
            ui.painter_at(self.rect).text(at, Align2::RIGHT_BOTTOM, text, FontId::proportional(12.0), Color32::from_white_alpha(110));
        }
        self.selected.retain(|id| level.find(id).is_some());
        if self.active.as_ref().is_some_and(|id| !self.selected.contains(id)) {
            self.active = None;
        }
        if self.renaming.as_ref().is_some_and(|r| level.find(&r.0).is_none()) {
            self.renaming = None;
        }
        if matches!(self.mode, Mode::Move { .. }) && self.selected.is_empty() {
            self.mode = Mode::Nothing;
        }
        self.show_fitted(&level);

        let pointer = ui.input(|i| i.pointer.latest_pos());
        let over = pointer.filter(|p| self.rect.contains(*p) && ui.rect_contains_pointer(self.rect));
        self.hovered = over.is_some();
        let typing = ui.memory(|m| m.focused().is_some());
        if !typing && self.adding.is_none() && self.renaming.is_none() && self.has_keys() {
            self.keys(ui, &mut commands);
        }
        if let Some(leave) = self.tab.take().filter(|_| self.hovered && !typing) {
            commands.push(if leave { Command::Leave } else { Command::Open });
        }

        // The background comes first, so that everything else is in front of it.
        let mut response = ui.interact(self.rect, ui.scope_id().with("graph"), Sense::click_and_drag());
        self.navigate(ui, &response, over);
        let moved = if let Mode::Move { from, .. } = self.mode { pointer.map(|p| (p - from) / self.zoom) } else { None };
        for item in &mut level.items {
            let by = moved.filter(|_| self.selected.contains(item.id));
            item.at = on_top(item.at, by.unwrap_or_default());
            // What was just added starts at the pointer, wherever it will go.
            if let (true, Some(pointer), true) = (by.is_some() && self.step.is_some(), pointer, self.organize) {
                item.at = on_top(self.to_graph(pointer), vec2(-WIDTH / 2.0, -HEADER / 2.0));
            }
            item.home = item.at;
            // When things are rearranged, it is easier to follow if they slide.
            let time = if by.is_some() { 0.0 } else { SLIDE };
            let id = egui::Id::unique(("slide", group.as_str(), item.id.as_str()));
            item.at = [0, 1].map(|k| ui.ctx().animate_value_with_time(id.with(k), item.home[k], time));
        }
        let hit = over.and_then(|p| self.hit(&level, p));
        let target = pointer.filter(|_| matches!(self.mode, Mode::Move { .. })).and_then(|p| self.wire_under(&level, p));

        let painter = ui.painter_at(self.rect);
        painter.rect_filled(self.rect, 0.0, BACK);
        self.dots(&painter);
        self.paint_links(&painter, &level, target);
        let front = |i: &usize| self.selected.contains(level.items[*i].id);
        let (top, bottom): (Vec<usize>, Vec<usize>) = (0..level.items.len()).partition(front);
        for i in bottom.into_iter().chain(top) {
            let more = self.item(ui, &painter, look, picker, &level, i, hit, &mut actions);
            response = response.union(more);
        }

        if let Some(link) = target {
            // In front, since the item being moved covers it.
            self.paint_wire(&painter, self.link_curve(&level, link), CHOSEN, false);
        }
        if let Some(hint) = hint.filter(|_| self.hovered) {
            let text = painter.layout(hint.into(), FontId::proportional(13.0), BRIGHT, self.rect.width() - 40.0);
            let at = pos2(self.rect.left() + 14.0, self.rect.bottom() - 14.0 - text.size().y);
            let frame = Rect::from_min_size(at, text.size()).expand2(vec2(8.0, 5.0));
            painter.rect_filled(frame, 5.0, Color32::from_black_alpha(210));
            painter.galley(at, text, BRIGHT);
        }
        self.mouse(ui, scene, &level, &response, pointer, hit, target, &mut actions);
        self.paint_mode(ui, &painter, scene, &level, pointer, hit);
        let menu = response.context_menu(|ui| self.menu(ui, &level, &mut commands));
        if let (Some(menu), Some(adding)) = (menu, &mut self.adding) {
            adding.search.beside(menu.response.rect);
        }
        self.add_menu(ui, scene, registry, &level, frame, &mut actions);
        if let Some(item) = self.wanted.take() {
            actions.push(Action::Change(self.add_item(scene, registry, &level, &item, None, frame)));
        }
        if let Some(over) = over.filter(|_| egui::DragAndDrop::has_payload_of_type::<Item>(ui.ctx())) {
            painter.rect_stroke(self.rect, 0.0, Stroke::new(2.0, CHOSEN), StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released())
                && let Some(item) = egui::DragAndDrop::take_payload::<Item>(ui.ctx())
            {
                actions.push(Action::Change(self.add_item(scene, registry, &level, &item, Some(over), frame)));
            }
        }
        if !commands.is_empty() || !actions.is_empty() {
            // They change what was just drawn.
            ui.request_repaint();
        }
        self.tag = tags::last(ui.ctx());
        for command in commands {
            self.run(command, scene, registry, &level, pointer, &mut actions);
        }
        // The row on the timeline: the layer that it is on, or the group itself.
        let row = self.active.as_ref().filter(|id| *id != group).and_then(|id| scene.layer_of(id).or(Some(id).filter(|id| scene.groups.contains_key(id))));
        if let Some(row) = row.filter(|r| self.layer.as_ref() != Some(r)) {
            self.layer = Some(row.clone());
            self.shown = level::shown(scene, row, frame).cloned();
            actions.push(Action::Layer(row.clone()));
        }
        let node = self.active.clone().filter(|id| scene.nodes.contains_key(id));
        if self.told != node {
            self.told = node.clone();
            actions.push(Action::Node(node));
        }
        actions
    }

    /// The path to this level, and buttons.
    fn bar(&mut self, ui: &mut Ui, scene: &Scene, commands: &mut Vec<Command>, actions: &mut Vec<Action>) {
        theme::bar().show(ui, |ui| ui.horizontal(|ui| {
            ui.set_min_height(26.0);
            let name = |id: &Id| scene.layers.get(id).map(|l| l.name.clone()).or(scene.groups.get(id).map(|g| g.name.clone()));
            let mut to = None;
            let path = std::iter::once(scene.info.name.clone()).chain(self.path.iter().map(|id| name(id).unwrap_or_default()));
            for (i, name) in path.enumerate() {
                if i > 0 {
                    ui.weak(">");
                }
                let here = i == self.path.len();
                let text = egui::RichText::new(name);
                let text = if here { text.font(theme::bold(12.5)).color(theme::STRONG) } else { text.color(theme::WEAK) };
                if ui.add(egui::Button::new(text).frame_when_inactive(false)).on_hover_text(if here { "You are here" } else { "Go back here" }).clicked() && !here {
                    to = Some(i);
                }
            }
            if let Some(i) = to {
                let from = self.path[i].clone();
                self.path.truncate(i);
                self.look_at(Some(from));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                ui.menu_button("?", |ui| {
                    egui::Grid::new("shortcuts").num_columns(2).spacing([18.0, 3.0]).show(ui, |ui| {
                        for (keys, what) in SHORTCUTS {
                            ui.strong(*keys);
                            ui.label(*what);
                            ui.end_row();
                        }
                    });
                })
                .response
                .on_hover_text("Shortcuts, which work while the pointer is over the graph");
                ui.menu_button("Organize", |ui| {
                    if ui.add_enabled(!self.organize, egui::Button::new("Organize now").shortcut_text("O")).clicked() {
                        commands.push(Command::Organize);
                    }
                    ui.separator();
                    ui.checkbox(&mut self.organize, "Always organize").on_hover_text("Keep everything arranged, instead of where you put it");
                    ui.checkbox(&mut self.hide_inactive, "Hide inactive")
                        .on_hover_text("Leave out drawings that don't show on the current frame, and effects without a visible input");
                });
                if theme::button(ui, &theme::icons::PLUS, "Add", false).on_hover_text("Add a drawing or an effect (Shift+A)").clicked() {
                    commands.push(Command::Add);
                }
                let bypassed = self.bypassed.iter().filter(|id| {
                    scene.nodes.contains_key(id) || scene.layers.contains_key(id) || scene.groups.contains_key(id)
                });
                let count = bypassed.count();
                if count > 0 {
                    let text = egui::RichText::new(format!("{count} bypassed")).color(ui.visuals().warn_fg_color);
                    if ui.button(text).on_hover_text("Some things are left out of the picture. Click to show everything again").clicked() {
                        self.bypassed.clear();
                        actions.push(Action::Bypass);
                    }
                }
            });
        }));
    }

    fn show_fitted(&mut self, level: &Level) {
        let Some(fit) = self.fit.take() else { return };
        let wanted = |i: &&level::Item| fit == Fit::All || self.selected.contains(i.id);
        let rects = level.items.iter().filter(wanted).map(|i| Rect::from_min_size(i.at.into(), i.size.into()));
        let Some(all) = rects.reduce(|a, b| a.union(b)) else { return };
        let room = (self.rect.size() - Vec2::splat(48.0)).max(Vec2::splat(20.0));
        self.zoom = (room.x / all.width()).min(room.y / all.height()).clamp(*ZOOM.start(), 1.0);
        self.center = all.center().to_vec2();
    }

    fn navigate(&mut self, ui: &Ui, response: &egui::Response, over: Option<Pos2>) {
        if response.dragged_by(PointerButton::Middle) || over.is_some() && ui.input(|i| i.pointer.middle_down()) {
            self.center -= ui.input(|i| i.pointer.delta()) / self.zoom;
        }
        let Some(pointer) = over.filter(|_| self.adding.is_none()) else { return };
        let (pinch, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta().y));
        let zoom = (self.zoom * pinch * (scroll / 300.0).exp()).clamp(*ZOOM.start(), *ZOOM.end());
        let from = pointer - self.rect.center();
        self.center += from / self.zoom - from / zoom;
        self.zoom = zoom;
    }

    fn keys(&mut self, ui: &Ui, commands: &mut Vec<Command>) {
        use Command::*;
        const CTRL_ALT: Modifiers = Modifiers::COMMAND.plus(Modifiers::ALT);
        // The ones with more keys come first, since plain keys also match them.
        let all = [
            (CTRL_ALT, Key::G, Ungroup),
            (Modifiers::COMMAND, Key::G, Group),
            (Modifiers::SHIFT, Key::A, Add),
            (Modifiers::ALT, Key::A, Command::None),
            (Modifiers::NONE, Key::A, All),
            (Modifiers::SHIFT, Key::D, Duplicate),
            (Modifiers::COMMAND, Key::X, DeleteReconnect),
            (Modifiers::NONE, Key::X, Delete),
            (Modifiers::NONE, Key::Delete, Delete),
            (Modifiers::NONE, Key::G, Move),
            (Modifiers::NONE, Key::F, Connect),
            (Modifiers::NONE, Key::M, Bypass),
            (Modifiers::NONE, Key::T, Tag),
            (Modifiers::NONE, Key::O, Organize),
            (Modifiers::NONE, Key::H, Collapse),
            (Modifiers::NONE, Key::F2, Rename),
            (Modifiers::NONE, Key::B, Box),
            (Modifiers::NONE, Key::L, Linked),
            (Modifiers::NONE, Key::Home, ShowAll),
            (Modifiers::NONE, Key::Period, ShowSelected),
        ];
        ui.input_mut(|i| {
            if !matches!(self.mode, Mode::Nothing) {
                if i.consume_key(Modifiers::NONE, Key::Escape) {
                    (self.mode, self.ignore) = (Mode::Nothing, true);
                }
                return;
            }
            // Windows sends "cut" instead of Ctrl+X.
            let before = i.events.len();
            i.events.retain(|e| !matches!(e, egui::Event::Cut));
            if i.events.len() < before {
                commands.push(DeleteReconnect);
            }
            commands.extend(all.into_iter().filter(|(modifiers, key, _)| i.consume_key(*modifiers, *key)).map(|c| c.2));
        });
    }

    /// The selected items that can be changed, so not the output.
    fn chosen(&self, level: &Level) -> Vec<Id> {
        let ids = level.items.iter().filter(|i| self.selected.contains(i.id) && i.kind != Kind::Output);
        ids.map(|i| i.id.clone()).collect()
    }

    /// Keeps everything where it is now.
    fn pinned(scene: &Scene, level: &Level) -> Result<Transaction, String> {
        if level.all_placed {
            return Ok(Transaction::new("", vec![]));
        }
        let (items, output) = level.places();
        cmd::set_positions(scene, &items, Some((level.group, output))).map_err(|e| e.to_string())
    }

    /// Makes a change while everything stays in its place.
    fn change<T>(scene: &Scene, level: &Level, next: impl FnOnce(&Scene) -> Result<(Transaction, T), cmd::Refused>) -> Result<(Transaction, T), String> {
        let mut extra = None;
        let all = Self::pinned(scene, level)?.then(scene, |s| {
            let (t, value) = next(s).map_err(|e| e.to_string())?;
            extra = Some(value);
            Ok::<_, String>(t)
        })?;
        Ok((all, extra.ok_or("Nothing changed")?))
    }

    fn run(&mut self, command: Command, scene: &Scene, registry: &Registry, level: &Level, pointer: Option<Pos2>, actions: &mut Vec<Action>) {
        let chosen = self.chosen(level);
        let mut say = |text: &str| actions.push(Action::Say(text.into()));
        let needs = [
            Command::Connect,
            Command::Move,
            Command::Duplicate,
            Command::Delete,
            Command::DeleteReconnect,
            Command::Bypass,
            Command::Tag,
            Command::Group,
            Command::Rename,
            Command::Linked,
        ];
        if needs.contains(&command) && chosen.is_empty() && !(command == Command::Move && !self.selected.is_empty()) {
            return say("Select something in the graph first");
        }
        let at = pointer.filter(|p| self.rect.contains(*p)).unwrap_or(self.rect.center());
        match command {
            Command::Add => self.adding = Some(Adding { search: Search::new(at), at: self.to_graph(at), wire: None }),
            Command::Move => (self.mode, self.step) = (Mode::Move { from: at, held: false }, None),
            Command::Box => self.mode = Mode::BoxNext,
            Command::All => {
                let own = level.items[..level.own()].iter().filter(|i| i.kind != Kind::Output);
                self.selected = own.map(|i| i.id.clone()).collect();
            }
            Command::None => (self.selected, self.active) = (HashSet::new(), None),
            Command::ShowAll => self.fit = Some(Fit::All),
            Command::ShowSelected => self.fit = Some(if self.selected.is_empty() { Fit::All } else { Fit::Selected }),
            Command::Linked => {
                // The output is connected to everything, so it doesn't count.
                let own = 1..level.own();
                let links: Vec<_> = level.links.iter().filter(|l| own.contains(&l.from) && own.contains(&l.to)).collect();
                loop {
                    let ends = links.iter().map(|l| [l.from, l.to].map(|i| level.items[i].id));
                    let more = ends.filter(|e| self.selected.contains(e[0]) != self.selected.contains(e[1]));
                    let more: Vec<Id> = more.flatten().cloned().collect();
                    if more.is_empty() {
                        break;
                    }
                    self.selected.extend(more);
                }
            }
            Command::Collapse => {
                let ids: Vec<&Id> = self.selected.iter().collect();
                let open = ids.iter().any(|id| !self.collapsed.contains(*id));
                for id in ids {
                    if open { self.collapsed.insert(id.clone()) } else { self.collapsed.remove(id) };
                }
            }
            Command::Bypass => {
                let on = chosen.iter().any(|id| !self.bypassed.contains(id));
                for id in chosen {
                    if on { self.bypassed.insert(id) } else { self.bypassed.remove(&id) };
                }
                actions.push(Action::Bypass);
            }
            Command::Tag => {
                let without: Vec<Id> = chosen.iter().filter(|id| !scene.is_tagged(id)).cloned().collect();
                let (ids, tag) = if without.is_empty() { (&chosen, None) } else { (&without, Some(self.tag)) };
                actions.push(Action::Change(cmd::set_tagged(scene, ids, tag).map_err(|e| e.to_string())));
            }
            Command::Color(tag) => actions.push(Action::Change(cmd::set_tagged(scene, &chosen, tag).map_err(|e| e.to_string()))),
            Command::Rename => {
                let id = self.active.clone().filter(|id| chosen.contains(id)).unwrap_or(chosen[0].clone());
                let group = scene.groups.get(&id).map(|g| g.name.clone());
                if let Some(name) = group.or(scene.nodes.get(&id).map(|n| level::label(registry, n))) {
                    self.renaming = Some((id, name, true));
                }
            }
            Command::Open => {
                let open = self.active.as_ref().or(chosen.first()).and_then(|id| level.find(id)).filter(|i| level.items[*i].inside.is_some());
                match open {
                    Some(i) => self.enter(level.items[i].id),
                    None if !self.path.is_empty() => self.leave(),
                    None => say("Select a group or a drawing to look inside it"),
                }
            }
            Command::Leave => self.leave(),
            Command::SavePreset => {
                // Inside a drawing, that is what is meant.
                let item = chosen.iter().find(|id| scene.groups.contains_key(id) || level.find(id).is_some_and(|i| level.items[i].inside.is_some()));
                match item.or(self.path.last()) {
                    Some(id) => actions.push(Action::SavePreset(id.clone())),
                    None => say("Select a group or a drawing first"),
                }
            }
            Command::Organize => {
                self.fit = Some(Fit::All);
                if self.organize {
                    say("\"Always organize\" is on, so everything is arranged already");
                } else if level.placed {
                    actions.push(Action::Change(cmd::reset_positions(scene, level.group).map_err(|e| e.to_string())));
                } else {
                    say("Everything is organized. It stays that way until you move something");
                }
            }
            Command::Connect => actions.push(Action::Change(self.connect_selected(scene, level, &chosen))),
            Command::Delete | Command::DeleteReconnect => {
                let change = cmd::remove_items(scene, &chosen, command == Command::DeleteReconnect);
                actions.push(Action::Change(change.map_err(|e| e.to_string())));
            }
            Command::Duplicate => {
                let change = Self::change(scene, level, |s| cmd::duplicate(s, &chosen)).map(|(t, ids)| {
                    self.active = ids.first().cloned();
                    self.selected = ids.into_iter().collect();
                    self.place_next(at, t)
                });
                actions.push(Action::Change(change));
            }
            Command::Group => {
                let middle = middle(level, &chosen);
                let used = |name: &String| scene.groups.values().any(|g| g.name == *name);
                let name = (1..).map(|n| format!("group {n}")).find(|n| !used(n)).unwrap_or_default();
                let group = |s: &Scene| {
                    let (t, id) = cmd::group_items(s, &chosen, &name)?;
                    let place = |s: &Scene| cmd::set_positions(s, &[(id.clone(), middle)], None);
                    let t = if level.placed { t.then(s, place)? } else { t };
                    Ok((Transaction { label: "Group".into(), ..t }, id))
                };
                let change = if level.placed { Self::change(scene, level, group) } else { group(scene).map_err(|e: cmd::Refused| e.to_string()) };
                actions.push(Action::Change(change.map(|(t, id)| {
                    self.select(id.clone(), false);
                    self.renaming = Some((id, name, true));
                    t
                })));
            }
            Command::Ungroup => {
                let groups: Vec<Id> = chosen.into_iter().filter(|id| scene.groups.contains_key(id)).collect();
                if groups.is_empty() {
                    return say("Select a group first");
                }
                actions.push(Action::Change(self.ungroup(scene, registry, level, &groups)));
            }
        }
    }

    /// Puts what was in each group around where the group was.
    fn ungroup(&mut self, scene: &Scene, registry: &Registry, level: &Level, groups: &[Id]) -> Result<Transaction, String> {
        let mut all = if level.placed { Self::pinned(scene, level)? } else { Transaction::new("", vec![]) };
        let mut out = HashSet::new();
        for id in groups {
            let inner = Level::new(scene, registry, id, 0, Options { collapsed: &self.collapsed, organize: false, hide_inactive: false });
            let mut places = inner.places().0;
            let inside: Vec<Id> = places.iter().map(|p| p.0.clone()).collect();
            let at = level.find(id).map_or([0.0; 2], |i| level.items[i].at);
            let by = Vec2::from(at) - Vec2::from(middle(&inner, &inside));
            places.iter_mut().for_each(|(_, at)| *at = on_top(*at, by));
            all = all.then(scene, |s| {
                let t = cmd::ungroup(s, id)?.0;
                // Its composite may be gone, if another one does the same.
                let kept = |s: &Scene| places.iter().filter(|p| cmd::parent(s, &p.0).is_some()).cloned().collect::<Vec<_>>();
                if level.placed { t.then(s, |s| cmd::set_positions(s, &kept(s), None)) } else { Ok(t) }
            }).map_err(|e: cmd::Refused| e.to_string())?;
            out.extend(inside);
        }
        if !level.placed {
            // Things that were placed inside their group go back to being arranged.
            all = all.then(scene, |s| cmd::reset_positions(s, level.group)).map_err(|e| e.to_string())?;
        }
        (self.active, self.selected) = (None, out);
        Ok(Transaction { label: "Ungroup".into(), ..all })
    }

    /// Connects everything selected to the last one selected. One thing alone
    /// goes to the composite, or else to the output. Several things without an
    /// effect among them are joined.
    fn connect_selected(&self, scene: &Scene, level: &Level, chosen: &[Id]) -> Result<Transaction, String> {
        let mut items: Vec<usize> = chosen.iter().filter_map(|id| level.find(id)).collect();
        items.sort_by(|a, b| level.items[*a].at[0].total_cmp(&level.items[*b].at[0]));
        let takes = |i: &usize| level.items[*i].takes_input;
        let active = self.active.as_ref().and_then(|id| level.find(id)).filter(|i| takes(i));
        let composite = cmd::composite(scene, level.group).and_then(|id| level.find(&id));
        let to = match items[..] {
            _ if self.selected.contains(level.group) => 0,
            [one] => composite.filter(|c| !level.feeds(*c, one) && !level.links.iter().any(|l| l.from == one && l.to == *c)).unwrap_or(0),
            _ => match active.or(items.iter().rev().copied().find(|i| takes(i))) {
                Some(to) => to,
                None => return Self::join(scene, level, &items, None),
            },
        };
        items.retain(|i| *i != to && !level.links.iter().any(|l| l.from == *i && l.to == to));
        items.iter().try_for_each(|from| check(level, *from, to))?;
        // Things on one layer never show at the same time, so they can share an input.
        let one = items.iter().all(|i| level.items[*i].layer.is_some() && scene.layer_of(level.items[*i].id) == scene.layer_of(level.items[items[0]].id));
        if items.len() > 1 && !one && level.items[to].kind != Kind::Composite {
            return Self::join(scene, level, &items, Some(to));
        }
        let mut out = Transaction::new("Connect", vec![]);
        for from in items {
            let (from, to) = (level.items[from].id, level.items[to].id);
            out = out.then(scene, |s| Ok::<_, String>(cmd::connect(s, from, to, "image")))?;
        }
        if out.edits.is_empty() { Err(cmd::Refused::AlreadyConnected.to_string()) } else { Ok(out) }
    }

    /// Joins several items with a new composite, since other nodes take one
    /// input. Without `to`, it takes the place of the first item.
    fn join(scene: &Scene, level: &Level, items: &[usize], to: Option<usize>) -> Result<Transaction, String> {
        let ids: Vec<Id> = items.iter().map(|i| level.items[*i].id.clone()).collect();
        let right = items.iter().map(|i| level.items[*i].home[0]).fold(f32::MIN, f32::max);
        let at = [right + WIDTH + layout::GAP[0], middle(level, &ids)[1]];
        let build = |s: &Scene| {
            let (mut t, composite) = cmd::add_graph_node(s, level.group, Node::new(cmd::COMPOSITE), at)?;
            for id in &ids {
                t = t.then(s, |s| Ok(cmd::connect(s, id, &composite, "image")))?;
            }
            if let Some(to) = to {
                t = t.then(s, |s| Ok(cmd::connect(s, &composite, level.items[to].id, "image")))?;
            }
            // Keep the level automatic if it was.
            let t = if level.placed { t } else { t.then(s, |s| cmd::reset_positions(s, level.group))? };
            Ok((Transaction { label: "Connect".into(), ..t }, ()))
        };
        if level.placed { Ok(Self::change(scene, level, build)?.0) } else { build(scene).map(|b| b.0).map_err(|e: cmd::Refused| e.to_string()) }
    }

    fn hit(&self, level: &Level, p: Pos2) -> Option<Hit> {
        let mut near: Option<(f32, Hit)> = None;
        let mut check = |at: [f32; 2], hit| {
            let d = self.to_screen(at).distance(p);
            if d < REACH && near.is_none_or(|n| d < n.0) {
                near = Some((d, hit));
            }
        };
        for (i, item) in level.items.iter().enumerate().filter(|(_, i)| i.kind != Kind::Outside) {
            if item.takes_input {
                for slot in 0..item.links.len().max(1) {
                    let link = item.links.get(slot).copied();
                    // A joined wire isn't a real one, so it can't be picked up.
                    check(level.end(i, slot), Hit::In(i, PICTURE, link.filter(|l| !level.links[*l].through)));
                }
            }
            if item.makes_image {
                check(level.start(i), Hit::Out(i, PICTURE));
            }
            // They are all in one place on something that is collapsed.
            for port in item.outputs.iter().filter(|_| !item.collapsed) {
                check(level.port(i, port, true), Hit::Out(i, End::of(port)));
            }
            for port in item.inputs.iter().filter(|_| !item.collapsed) {
                let link = level.links.iter().position(|l| l.to == i && l.value.is_some_and(|v| v.1 == port.name));
                check(level.port(i, port, false), Hit::In(i, End::of(port), link));
            }
        }
        let body = || {
            let inside = |i: &usize| self.item_rect(&level.items[*i]).contains(p);
            let mut all: Vec<usize> = (0..level.own()).filter(inside).collect();
            // Selected ones are in front.
            all.sort_by_key(|i| (self.selected.contains(level.items[*i].id), *i));
            let i = all.pop()?;
            let row = |slot: &usize| self.input_rect(level, i, *slot).contains(p);
            let rows = if level.items[i].kind == Kind::Composite && !level.items[i].collapsed { level.items[i].links.len() } else { 0 };
            Some((0..rows).find(row).map_or(Hit::Body(i), |slot| Hit::Row(i, slot)))
        };
        near.map(|n| n.1).or_else(body)
    }

    fn item_rect(&self, item: &level::Item) -> Rect {
        Rect::from_min_size(self.to_screen(item.at), Vec2::from(item.size) * self.zoom)
    }

    /// The row of an input of a composite.
    fn input_rect(&self, level: &Level, item: usize, slot: usize) -> Rect {
        let at = level.end(item, slot);
        let corner = self.to_screen([at[0], at[1] - INPUT / 2.0]);
        Rect::from_min_size(corner, vec2(level.items[item].size[0], INPUT) * self.zoom)
    }

    /// The points of a wire on the screen.
    fn curve(&self, from: Pos2, to: Pos2) -> Vec<Pos2> {
        let pull = ((to.x - from.x).abs() * 0.5).max((to.y - from.y).abs().min(60.0 * self.zoom) * 0.5);
        let points = [from, from + vec2(pull, 0.0), to - vec2(pull, 0.0), to];
        let shape = egui::epaint::CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, Stroke::NONE);
        (0..=24).map(|i| shape.sample(i as f32 / 24.0)).collect()
    }
    fn link_curve(&self, level: &Level, link: usize) -> Vec<Pos2> {
        let (from, to) = level.ends(link);
        self.curve(self.to_screen(from), self.to_screen(to))
    }

    /// The wire that the one item being moved would be put into: the nearest one
    /// to the pointer that it touches.
    fn wire_under(&self, level: &Level, pointer: Pos2) -> Option<usize> {
        let mut chosen = self.selected.iter();
        let (Some(id), None) = (chosen.next(), chosen.next()) else { return None };
        let i = level.find(id).filter(|i| *i != 0)?;
        let item = &level.items[i];
        let unused = |l: &level::Link| l.from != i || l.automatic || l.value.is_some();
        // One that was only added changes the whole group, and can still go anywhere.
        let new = item.links.is_empty() || item.kind == Kind::Effect && item.links.iter().all(|l| level.links[*l].automatic);
        if !item.takes_input || !new || !level.links.iter().all(unused) {
            return None;
        }
        // Close is enough.
        let rect = self.item_rect(item).expand(REACH);
        let mut best = None;
        for (l, _) in level.links.iter().enumerate().filter(|(_, l)| l.from != i && l.to != i && !l.crossing && !l.through && l.value.is_none()) {
            let near = self.link_curve(level, l).into_iter().filter(|p| rect.contains(*p)).map(|p| p.distance(pointer));
            if let Some(d) = near.reduce(f32::min).filter(|d| best.is_none_or(|(b, _)| *d < b)) {
                best = Some((d, l));
            }
        }
        best.map(|b| b.1)
    }

    #[expect(clippy::too_many_arguments)]
    fn mouse(
        &mut self,
        ui: &Ui,
        scene: &Scene,
        level: &Level,
        response: &egui::Response,
        pointer: Option<Pos2>,
        hit: Option<Hit>,
        target: Option<usize>,
        actions: &mut Vec<Action>,
    ) {
        let (down, pressed, origin, modifiers) =
            ui.input(|i| (i.pointer.any_down(), i.pointer.primary_pressed(), i.pointer.press_origin(), i.modifiers));
        let Some(pointer) = pointer else { return };
        if self.ignore {
            self.ignore = down || ui.input(|i| i.pointer.any_released());
            return;
        }
        match std::mem::replace(&mut self.mode, Mode::Nothing) {
            Mode::Move { from, held } => {
                let cancel = ui.input(|i| i.pointer.secondary_pressed());
                let enter = !held && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                if cancel {
                    self.ignore = true;
                } else if if held { !down } else { pressed || enter } {
                    self.ignore = down;
                    let step = self.step.take();
                    // With "Always organize", a new item already has its place.
                    let placed = self.organize && step.is_some() && target.is_none();
                    if (pointer != from || target.is_some()) && !placed {
                        let change = self.finish_move(scene, level, target);
                        actions.push(Action::Change(change.map(|t| if let Some(step) = step { t.merged(&step) } else { t })));
                    }
                } else {
                    self.mode = Mode::Move { from, held };
                    ui.set_cursor_icon(CursorIcon::Grabbing);
                }
            }
            Mode::Wire { item, back, end, picked } => {
                if ui.input(|i| i.pointer.secondary_pressed()) {
                    self.ignore = true;
                } else if down {
                    self.mode = Mode::Wire { item, back, end, picked };
                } else if let Some(change) = self.finish_wire(scene, level, &item, back, end, picked, pointer, hit) {
                    actions.push(Action::Change(change));
                }
            }
            Mode::Order { composite, from } => {
                ui.set_cursor_icon(CursorIcon::Grabbing);
                if ui.input(|i| i.pointer.secondary_pressed()) {
                    self.ignore = true;
                } else if down {
                    self.mode = Mode::Order { composite, from };
                } else if let Some(i) = level.find(&composite)
                    && let Some(gap) = level.gap(i, self.to_graph(pointer)[1], true)
                {
                    let change = reorder(scene, level, i, &from, gap);
                    // Where it already was, there is nothing to undo.
                    if change.as_ref().map_or(true, |t| !t.edits.is_empty()) {
                        actions.push(Action::Change(change));
                    }
                }
            }
            Mode::BoxNext => {
                ui.set_cursor_icon(CursorIcon::Crosshair);
                if pressed && self.rect.contains(pointer) {
                    self.mode = Mode::Box { from: self.to_graph(pointer) };
                } else if ui.input(|i| i.pointer.secondary_pressed()) {
                    self.ignore = true;
                } else {
                    self.mode = Mode::BoxNext;
                }
            }
            Mode::Box { from } if down => self.mode = Mode::Box { from },
            Mode::Box { from } => {
                let area = Rect::from_two_pos(self.to_screen(from), pointer);
                if !modifiers.shift {
                    (self.selected, self.active) = (HashSet::new(), None);
                }
                let own = level.items[..level.own()].iter();
                let inside: Vec<Id> = own.filter(|i| self.item_rect(i).intersects(area)).map(|i| i.id.clone()).collect();
                self.selected.extend(inside);
            }
            Mode::Cut { mut path } => {
                if path.last().is_none_or(|p| p.distance(pointer) > 2.0) {
                    path.push(pointer);
                }
                if down {
                    self.mode = Mode::Cut { path };
                } else if let Some(action) = self.cut(scene, level, &path) {
                    actions.push(action);
                }
            }
            Mode::Nothing => self.start(ui, scene, level, response, pointer, origin, hit, modifiers),
        }
    }

    /// Starts something, or handles a click.
    #[expect(clippy::too_many_arguments)]
    fn start(&mut self, ui: &Ui, scene: &Scene, level: &Level, response: &egui::Response, pointer: Pos2, origin: Option<Pos2>, hit: Option<Hit>, modifiers: Modifiers) {
        if response.drag_started_by(PointerButton::Secondary) && modifiers.command {
            self.mode = Mode::Cut { path: vec![origin.unwrap_or(pointer), pointer] };
            return;
        }
        if response.drag_started_by(PointerButton::Primary) {
            let origin = origin.unwrap_or(pointer);
            match self.hit(level, origin) {
                Some(Hit::Out(i, end)) => self.mode = Mode::Wire { item: level.items[i].id.clone(), back: false, end, picked: None },
                Some(Hit::In(i, end, None)) => self.mode = Mode::Wire { item: level.items[i].id.clone(), back: true, end, picked: None },
                Some(Hit::In(_, _, Some(link))) => {
                    let l = &level.links[link];
                    // The far end stays, even if it is in another group.
                    let picked = Some((l.wire.clone(), level.items[l.to].id.clone()));
                    let output = l.value.and_then(|v| level.items[l.from].outputs.iter().find(|p| p.name == v.0));
                    let end = output.map_or(PICTURE, End::of);
                    self.mode = Mode::Wire { item: level.items[l.from].id.clone(), back: false, end, picked };
                }
                Some(Hit::Row(i, slot)) if let Some(from) = source(scene, level, i, slot) => {
                    self.mode = Mode::Order { composite: level.items[i].id.clone(), from };
                }
                Some(Hit::Body(i) | Hit::Row(i, _)) => {
                    let id = level.items[i].id;
                    if !self.selected.contains(id) {
                        self.select(id.clone(), modifiers.shift);
                    }
                    self.active = Some(id.clone());
                    (self.mode, self.step) = (Mode::Move { from: origin, held: true }, None);
                }
                None => self.mode = Mode::Box { from: self.to_graph(origin) },
            }
            return;
        }
        let clicked = match hit {
            Some(Hit::Body(i) | Hit::Row(i, _) | Hit::Out(i, _) | Hit::In(i, ..)) => Some(level.items[i].id),
            None => None,
        };
        if response.double_clicked() {
            let open = clicked.and_then(|id| level.find(id)).filter(|i| level.items[*i].inside.is_some());
            if let Some(i) = open {
                self.enter(level.items[i].id);
            }
        } else if response.clicked() {
            match clicked {
                Some(id) if modifiers.shift && self.selected.contains(id) => {
                    self.selected.remove(id);
                }
                Some(id) => self.select(id.clone(), modifiers.shift),
                None if !modifiers.shift => (self.selected, self.active) = (HashSet::new(), None),
                None => {}
            }
        } else if response.secondary_clicked() {
            match clicked {
                Some(id) if !self.selected.contains(id) => self.select(id.clone(), false),
                Some(_) => {}
                None => {
                    (self.selected, self.active) = (HashSet::new(), None);
                    self.adding = Some(Adding { search: Search::beside_menu(pointer), at: self.to_graph(pointer), wire: None });
                }
            }
        }
        if matches!(hit, Some(Hit::Out(..) | Hit::In(..))) && response.hovered() {
            ui.set_cursor_icon(CursorIcon::Crosshair);
        } else if matches!(hit, Some(Hit::Row(..))) && response.hovered() {
            ui.set_cursor_icon(CursorIcon::Grab);
        }
    }

    /// `level` already has the items where they were moved to.
    fn finish_move(&self, scene: &Scene, level: &Level, target: Option<usize>) -> Result<Transaction, String> {
        let (mut items, mut output) = level.places();
        if let Some((link, id)) = target.map(|t| &level.links[t]).zip(self.selected.iter().next()) {
            let (from, to) = (&level.items[link.from], &level.items[link.to]);
            // It goes right after what feeds it, and the rest makes room.
            let step = WIDTH + layout::GAP[0];
            let at = [from.home[0] + step, from.home[1]];
            let edge = to.home[0];
            let room = (at[0] + step - edge).max(0.0);
            for (other, place) in &mut items {
                if other == id {
                    *place = at;
                } else if place[0] >= edge {
                    place[0] += room;
                }
            }
            if output[0] >= edge {
                output[0] += room;
            }
            if self.organize {
                return cmd::insert(scene, id, from.id, to.id).map_err(|e| e.to_string());
            }
            let moved = cmd::set_positions(scene, &items, Some((level.group, output))).map_err(|e| e.to_string())?;
            return moved.then(scene, |s| cmd::insert(s, id, from.id, to.id)).map_err(|e| e.to_string());
        }
        if self.organize {
            return Err("\"Always organize\" is on. Turn it off under Organize to place things yourself".into());
        }
        cmd::set_positions(scene, &items, Some((level.group, output))).map_err(|e| e.to_string())
    }

    #[expect(clippy::too_many_arguments)]
    fn finish_wire(
        &mut self,
        scene: &Scene,
        level: &Level,
        item: &Id,
        back: bool,
        end: End,
        picked: Option<(Id, Id)>,
        pointer: Pos2,
        hit: Option<Hit>,
    ) -> Option<Result<Transaction, String>> {
        let over = hit.map(|h| match h {
            Hit::Out(i, _) | Hit::In(i, ..) | Hit::Row(i, _) | Hit::Body(i) => i,
        });
        let own = level.items.iter().position(|i| i.id == item)?;
        let Some(over) = over else {
            if !self.rect.contains(pointer) {
                return None;
            }
            if let Some((wire, _)) = picked {
                return Some(cmd::disconnect(scene, &wire).map_err(|e| e.to_string()));
            }
            let wire = Some((item.clone(), back, end));
            self.adding = Some(Adding { search: Search::new(pointer), at: self.to_graph(pointer), wire });
            return None;
        };
        let (from, to) = if back { (over, own) } else { (own, over) };
        // Let go where it started.
        if from == to {
            return None;
        }
        let ends = match find_ends(level, from, to, back, end, hit) {
            Ok(ends) => ends,
            Err(e) => return Some(Err(e)),
        };
        let same = |l: &level::Link| {
            l.from == from && l.to == to && l.value == ends.1.name.map(|input| (ends.0.name.unwrap_or("image"), input))
        };
        // On a composite, it also matters between which others it is dropped.
        let gap = if back || ends.1 != PICTURE { None } else { level.gap(to, self.to_graph(pointer)[1], false) };
        if let Some((wire, _)) = &picked
            && level.links.iter().any(|l| l.wire == wire && same(l))
        {
            let from = &scene.wires.get(wire)?.from;
            return Some(reorder(scene, level, to, from, gap?)).filter(|t| t.as_ref().map_or(true, |t| !t.edits.is_empty()));
        }
        if level.links.iter().any(same) {
            return Some(Err(cmd::Refused::AlreadyConnected.to_string()));
        }
        // A wire that was picked up could start deeper inside the item.
        let from = picked.as_ref().and_then(|p| scene.wires.get(&p.0)).map_or(level.items[from].id, |w| &w.from);
        let before = gap.and_then(|gap| source(scene, level, to, gap));
        let to = level.items[to].id;
        let first = match &picked {
            Some((wire, _)) => cmd::disconnect(scene, wire).map_err(|e| e.to_string()),
            None => Ok(Transaction::new("", vec![])),
        };
        let change = first.and_then(|t| t.then(scene, |s| connect(s, from, to, ends)).map_err(|e: cmd::Refused| e.to_string()));
        Some(match gap {
            // If it can't go there, it is at least connected.
            Some(_) => change.map(|t| match t.clone().then(scene, |s| cmd::reorder_input(s, to, from, before.as_ref())) {
                Ok(all) => Transaction { label: t.label, ..all },
                Err(_) => t,
            }),
            None => change,
        })
    }

    fn cut(&self, scene: &Scene, level: &Level, path: &[Pos2]) -> Option<Action> {
        let crossed = |link: &usize| {
            let curve = self.link_curve(level, *link);
            curve.windows(2).any(|a| path.windows(2).any(|b| cross([a[0], a[1]], [b[0], b[1]])))
        };
        let links: Vec<&level::Link> = (0..level.links.len()).filter(|l| !level.links[*l].through).filter(crossed).map(|l| &level.links[l]).collect();
        links.first()?;
        let mut out = Ok(Transaction::new("Cut wires", vec![]));
        for wire in links.iter().map(|l| l.wire) {
            // The pegs of a layer go together, so this one may be gone already.
            let cut = |s: &Scene| if s.wires.contains_key(wire) { cmd::disconnect(s, wire) } else { Ok(Transaction::new("", vec![])) };
            out = out.and_then(|t| t.then(scene, cut));
        }
        Some(Action::Change(out.map(|t| Transaction { label: "Cut wires".into(), ..t }).map_err(|e| e.to_string())))
    }

    fn dots(&self, painter: &Painter) {
        let mut step = 24.0 * self.zoom;
        while step < 16.0 {
            step *= 4.0;
        }
        let start = self.to_screen([0.0; 2]) - self.rect.min;
        let (mut x, top) = (self.rect.left() + start.x.rem_euclid(step), self.rect.top() + start.y.rem_euclid(step));
        while x < self.rect.right() {
            let mut y = top;
            while y < self.rect.bottom() {
                painter.circle_filled(pos2(x, y), 1.0, Color32::from_white_alpha(22));
                y += step;
            }
            x += step;
        }
    }

    fn paint_links(&self, painter: &Painter, level: &Level, target: Option<usize>) {
        let picked = if let Mode::Wire { picked: Some((wire, _)), .. } = &self.mode { Some(wire) } else { None };
        for (i, link) in level.links.iter().enumerate().filter(|(_, l)| picked != Some(l.wire)) {
            let near = [link.from, link.to].iter().any(|i| *i != 0 && self.selected.contains(level.items[*i].id));
            let plain = match level.carries(link) {
                _ if link.automatic => AUTOMATIC,
                ValueType::Image if link.value.is_none() => WIRE,
                kind => color_of(kind),
            };
            let color = if target == Some(i) { CHOSEN } else if near { BRIGHT } else { plain };
            self.paint_wire(painter, self.link_curve(level, i), color, link.crossing || link.through);
        }
    }

    fn paint_wire(&self, painter: &Painter, points: Vec<Pos2>, color: Color32, dashed: bool) {
        let width = (2.2 * self.zoom).clamp(1.0, 4.0);
        if dashed {
            painter.extend(Shape::dashed_line(&points, Stroke::new(width, color), 7.0, 5.0));
        } else {
            painter.line(points.clone(), Stroke::new(width + 2.0, Color32::from_black_alpha(110)));
            painter.line(points, Stroke::new(width, color));
        }
    }

    /// The line where a composite's input would go.
    fn paint_gap(&self, painter: &Painter, level: &Level, item: usize, gap: usize) {
        let at = level.end(item, 0);
        let left = self.to_screen([at[0], at[1] + (gap as f32 - 0.5) * INPUT]);
        let right = left.x + level.items[item].size[0] * self.zoom;
        painter.hline(left.x - 6.0..=right + 6.0, left.y, Stroke::new(3.0, CHOSEN));
    }

    /// What is on top of the items: a new wire, a box or a cut.
    fn paint_mode(&self, ui: &Ui, painter: &Painter, scene: &Scene, level: &Level, pointer: Option<Pos2>, hit: Option<Hit>) {
        let Some(pointer) = pointer else { return };
        let loose = self.adding.as_ref().and_then(|a| Some((a.wire.as_ref()?, a.search.screen)));
        let wire = match &self.mode {
            Mode::Wire { item, back, end, .. } => Some((item, *back, *end, pointer)),
            _ => loose.map(|((item, back, end), at)| (item, *back, *end, at)),
        };
        if let Some((id, back, end, to)) = wire
            && let Some(i) = level.items.iter().position(|i| i.id == id)
        {
            let item = &level.items[i];
            let port = if back { &item.inputs } else { &item.outputs }.iter().find(|p| Some(p.name) == end.name);
            let from = self.to_screen(match port {
                Some(port) => level.port(i, port, !back),
                None if back => level.end(i, 0),
                None => level.start(i),
            });
            let points = if back { self.curve(to, from) } else { self.curve(from, to) };
            self.paint_wire(painter, points, CHOSEN, false);
            let over = hit.map(|h| match h {
                Hit::Out(i, _) | Hit::In(i, ..) | Hit::Row(i, _) | Hit::Body(i) => i,
            });
            if let Some(over) = over.filter(|o| *o != i && loose.is_none()) {
                let (a, b) = if back { (over, i) } else { (i, over) };
                let color = if find_ends(level, a, b, back, end, hit).is_ok() { CHOSEN } else { CUT };
                painter.rect_stroke(self.item_rect(&level.items[over]), 6.0 * self.zoom, Stroke::new(2.0, color), StrokeKind::Outside);
                if let Some(gap) = level.gap(over, self.to_graph(pointer)[1], false).filter(|_| !back && end == PICTURE) {
                    self.paint_gap(painter, level, over, gap);
                }
            }
        }
        match &self.mode {
            Mode::Order { composite, from } => {
                let Some(i) = level.find(composite) else { return };
                if let Some(gap) = level.gap(i, self.to_graph(pointer)[1], true) {
                    self.paint_gap(painter, level, i, gap);
                }
                let slot = level.items[i].links.iter().position(|l| scene.wires.get(level.links[*l].wire).is_some_and(|w| w.from == *from));
                if let Some(slot) = slot {
                    let place = self.input_rect(level, i, slot);
                    let place = place.translate(vec2(0.0, pointer.y - place.center().y)).shrink2(vec2(8.0, 1.0) * self.zoom);
                    painter.rect_filled(place, 4.0 * self.zoom, theme::RAISED);
                    painter.rect_stroke(place, 4.0 * self.zoom, Stroke::new(1.0, CHOSEN), StrokeKind::Inside);
                    let title = &level.items[level.links[level.items[i].links[slot]].from].title;
                    painter.text(place.left_center() + vec2(18.0 * self.zoom, 0.0), Align2::LEFT_CENTER, title, FontId::proportional(12.0 * self.zoom), BRIGHT);
                }
            }
            Mode::Box { from } => {
                let area = Rect::from_two_pos(self.to_screen(*from), pointer);
                painter.rect_filled(area, 0.0, Color32::from_white_alpha(14));
                painter.rect_stroke(area, 0.0, Stroke::new(1.0, Color32::from_white_alpha(140)), StrokeKind::Inside);
            }
            Mode::Cut { path } => {
                painter.line(path.iter().copied().chain([pointer]).collect(), Stroke::new(1.5, CUT));
            }
            _ => {}
        }
        if !matches!(self.mode, Mode::Nothing) {
            ui.request_repaint();
        }
    }

    /// Draws an item and its settings.
    #[expect(clippy::too_many_arguments)]
    fn item(&mut self, ui: &mut Ui, painter: &Painter, look: Look, picker: &mut Picker, level: &Level, i: usize, hit: Option<Hit>, actions: &mut Vec<Action>) -> egui::Response {
        let (item, zoom) = (&level.items[i], self.zoom);
        let rect = self.item_rect(item);
        let selected = self.selected.contains(item.id);
        let widget = ui.scope_id().with(("item", item.id.as_str()));
        let sense = if item.kind == Kind::Outside { Sense::hover() } else { Sense::click_and_drag() };
        let response = ui.interact(rect.intersect(self.rect), widget, sense);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &item.title));
        if !rect.expand(REACH).intersects(self.rect) {
            return response;
        }
        let bypassed = self.bypassed.contains(item.id);
        // What isn't active is there, but fainter.
        let faint = if bypassed || item.kind == Kind::Outside { 0.4 } else if item.active { 1.0 } else { 0.55 };
        let dim = |c: Color32| c.gamma_multiply(faint);
        let color = match item.kind {
            Kind::Source => DRAWING,
            Kind::Effect => NODE,
            Kind::Group => GROUP,
            Kind::Composite => COMPOSITE,
            Kind::Value => VALUE,
            Kind::Output => OUTPUT,
            Kind::Outside => PLAIN,
        };
        let round = (7.0 * zoom).round() as u8;
        let header = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + HEADER * zoom));
        let shadow = egui::Shadow { offset: [0, (5.0 * zoom) as i8], blur: (16.0 * zoom) as u8, spread: 0, color: Color32::from_black_alpha(120) };
        painter.add(shadow.as_shape(rect, CornerRadius::same(round)));
        // Solid first, so that wires don't show through a dim item.
        painter.rect_filled(rect, CornerRadius::same(round), BACK);
        painter.rect_filled(rect, CornerRadius::same(round), dim(BODY));
        let top = CornerRadius { nw: round, ne: round, sw: if item.collapsed { round } else { 0 }, se: if item.collapsed { round } else { 0 } };
        // A tint of its color, with a full stripe of it on top.
        painter.rect_filled(header, top, dim(BODY.lerp_to_gamma(color, 0.5)));
        let light = pos2(rect.right() - round as f32, rect.top() + 0.75 * zoom);
        painter.hline(rect.left() + round as f32..=light.x, light.y, Stroke::new(1.5 * zoom, dim(color.lerp_to_gamma(Color32::WHITE, 0.35))));
        let (line, edge) = if self.active.as_ref() == Some(item.id) && selected {
            (2.0, BRIGHT)
        } else if selected {
            (2.0, CHOSEN)
        } else {
            (1.0, if response.hovered() { Color32::from_white_alpha(70) } else { Color32::from_white_alpha(20) })
        };
        painter.rect_stroke(rect, CornerRadius::same(round), Stroke::new(line, edge), StrokeKind::Outside);

        // Half sizes are enough, and don't need so many versions of each letter.
        let font = |size: f32| FontId::proportional((size * zoom * 2.0).round().max(2.0) / 2.0);
        let pad = 10.0 * zoom;
        let text = |at: Pos2, text: &str, size: f32, color: Color32, width: f32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font(size), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
            let galley = painter.layout_job(job);
            painter.galley(at - vec2(0.0, galley.size().y / 2.0), galley, color);
        };
        let left = rect.left() + pad;
        if self.renaming.as_ref().is_none_or(|r| r.0 != *item.id) {
            let title = if bypassed { format!("{} (bypassed)", item.title) } else { item.title.clone() };
            let mut job = egui::text::LayoutJob::simple_singleline(title, theme::bold((12.5 * zoom * 2.0).round().max(2.0) / 2.0), dim(BRIGHT));
            let mark = if item.tag.is_some() { 18.0 * zoom } else { 0.0 };
            job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 2.0 * pad - mark).max(1.0));
            let galley = painter.layout_job(job);
            painter.galley(pos2(left, header.center().y - galley.size().y / 2.0), galley, BRIGHT);
        }
        if let Some(tag) = item.tag {
            tags::paint_dot(painter, pos2(rect.right() - pad - 3.0 * zoom, header.center().y), 4.6 * zoom, dim(tags::color(tag)));
        }
        if !item.collapsed && zoom > 0.45 && (item.takes_input || item.makes_image) {
            let y = self.to_screen(level.start(i)).y;
            let count = item.links.len();
            let light = dim(Color32::from_white_alpha(150));
            if let Some(layer) = item.layer {
                // The layer only says when it is active, so it is small.
                paint_icon(painter, pos2(left + 5.0 * zoom, y), 0.45 * zoom, &theme::icons::LAYER, light);
                text(pos2(left + 14.0 * zoom, y), layer, 11.0, light, rect.width() - 2.0 * pad - 14.0 * zoom);
            } else {
                let note = match count {
                    0 if item.kind == Kind::Composite => "Connect pictures here",
                    2.. if item.takes_input => "Front on top",
                    _ => &item.note,
                };
                text(pos2(left, y), note, 11.0, light, rect.width() - 2.0 * pad);
            }
        }

        if item.kind == Kind::Composite && !item.collapsed && zoom > 0.45 {
            let dragged = |slot: usize| matches!(&self.mode, Mode::Order { composite, from } if composite == item.id && source(look.scene, level, i, slot).as_ref() == Some(from));
            for (slot, link) in item.links.iter().enumerate() {
                let place = self.input_rect(level, i, slot).shrink2(vec2(8.0, 1.0) * zoom);
                let over = hit == Some(Hit::Row(i, slot)) && matches!(self.mode, Mode::Nothing);
                painter.rect_filled(place, 4.0 * zoom, dim(Color32::from_white_alpha(if over { 34 } else { 14 })));
                // Something to grab.
                for (x, y) in [(5.0, -3.0), (5.0, 0.0), (5.0, 3.0), (8.5, -3.0), (8.5, 0.0), (8.5, 3.0)] {
                    painter.circle_filled(place.left_center() + vec2(x, y) * zoom, 0.9 * zoom, dim(Color32::from_white_alpha(if over { 200 } else { 90 })));
                }
                let from = &level.items[level.links[*link].from];
                let color = if dragged(slot) { Color32::from_white_alpha(60) } else if from.active { Color32::from_white_alpha(210) } else { Color32::from_white_alpha(120) };
                let arrows = over && item.links.len() > 1;
                text(place.left_center() + vec2(15.0 * zoom, 0.0), &from.title, 11.5, dim(color), place.width() - if arrows { 52.0 } else { 20.0 } * zoom);
                if !arrows {
                    continue;
                }
                for (up, x) in [(true, 27.0), (false, 10.0)] {
                    let at = place.right_center() - vec2(x * zoom, 0.0);
                    let spot = Rect::from_center_size(at, vec2(17.0, INPUT) * zoom);
                    let possible = if up { slot > 0 } else { slot + 1 < item.links.len() };
                    let button = ui.interact(spot.intersect(self.rect), ui.scope_id().with(("order", item.id.as_str(), slot, up)), if possible { Sense::click() } else { Sense::hover() });
                    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, possible, if up { "Bring forward" } else { "Send backward" }));
                    let way = if up { -1.0 } else { 1.0 };
                    let points = [vec2(-4.0, -2.0 * way), vec2(4.0, -2.0 * way), vec2(0.0, 2.8 * way)].map(|p| at + p * zoom);
                    let color = if !possible { Color32::from_white_alpha(40) } else if button.hovered() { CHOSEN } else { BRIGHT };
                    painter.add(Shape::convex_polygon(points.to_vec(), color, Stroke::NONE));
                    let hint = if up { "Bring forward. Shift brings it to the front" } else { "Send backward. Shift sends it to the back" };
                    if button.clicked()
                        && let Some(from) = source(look.scene, level, i, slot)
                    {
                        let far = ui.input(|i| i.modifiers.shift);
                        let gap = match (up, far) {
                            (true, true) => 0,
                            (true, false) => step_over(look.scene, level, i, slot, true),
                            (false, true) => item.links.len(),
                            (false, false) => step_over(look.scene, level, i, slot, false),
                        };
                        actions.push(Action::Change(reorder(look.scene, level, i, &from, gap)));
                    }
                    button.on_hover_text(hint);
                }
            }
        }

        let socket = |at: [f32; 2], kind: ValueType, over: bool| {
            let at = self.to_screen(at);
            let radius = 4.5 * zoom.max(0.6) + if over { 2.0 } else { 0.0 };
            painter.circle(at, radius, dim(color_of(kind)), Stroke::new(1.0, Color32::from_black_alpha(200)));
        };
        if item.kind != Kind::Outside {
            if item.takes_input {
                let slots = if item.collapsed { 1 } else { item.links.len().max(1) };
                let ends = [0, slots - 1].map(|s| self.to_screen(level.end(i, s)));
                // Several inputs share one long socket.
                painter.line_segment(ends, Stroke::new(9.0 * zoom, dim(color_of(ValueType::Image).gamma_multiply(0.5))));
                for slot in 0..slots {
                    let link = item.links.get(slot).copied();
                    socket(level.end(i, slot), ValueType::Image, hit == Some(Hit::In(i, PICTURE, link)));
                }
            }
            if item.makes_image {
                socket(level.start(i), ValueType::Image, hit == Some(Hit::Out(i, PICTURE)));
            }
            for (port, out) in item.outputs.iter().map(|p| (p, true)).chain(item.inputs.iter().map(|p| (p, false))) {
                let wired = level.links.iter().any(|l| l.value.is_some_and(|v| if out { l.from == i && v.0 == port.name } else { l.to == i && v.1 == port.name }));
                if item.collapsed && !wired {
                    continue;
                }
                let at = level.port(i, port, out);
                let over = matches!(hit, Some(Hit::Out(n, end)) if out && n == i && end == End::of(port))
                    || matches!(hit, Some(Hit::In(n, end, _)) if !out && n == i && end == End::of(port));
                socket(at, port.kind, over);
                if !item.collapsed && zoom > 0.45 && !port.label.is_empty() {
                    let at = self.to_screen(at);
                    let light = dim(Color32::from_white_alpha(200));
                    if out {
                        painter.text(at - vec2(pad, 0.0), Align2::RIGHT_CENTER, port.label, font(12.0), light);
                    } else {
                        painter.text(at + vec2(pad, 0.0), Align2::LEFT_CENTER, port.label, font(12.0), light);
                    }
                }
            }
        }
        if !item.collapsed && zoom > 0.45 && !bypassed {
            self.settings(ui, look, picker, level, i, rect, &font, actions);
        }
        self.rename_box(ui, look.scene, look.swatches.registry(), item.id, header, font(13.0), actions);
        match item.layer {
            Some(layer) if item.active && item.note == "Drawing" || item.active && item.note.is_empty() => response.on_hover_text_at_pointer(format!("On the layer \"{layer}\"")),
            Some(layer) if item.active => response.on_hover_text_at_pointer(format!("On the layer \"{layer}\". {}", item.note)),
            Some(layer) => response.on_hover_text_at_pointer(format!("On the layer \"{layer}\", which doesn't show it on this frame")),
            None => response,
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn settings(&mut self, ui: &mut Ui, look: Look, picker: &mut Picker, level: &Level, i: usize, rect: Rect, font: &dyn Fn(f32) -> FontId, actions: &mut Vec<Action>) {
        let scene = look.scene;
        let Some(settings) = &level.items[i].settings else { return };
        let (id, node, now) = (settings.id, settings.node, &settings.now);
        let zoom = self.zoom;
        let top = self.to_screen([0.0, level.settings_top(i)]).y;
        let always = level.items[i].always;
        for (row, setting) in settings.list.iter().chain(always.map(|_| &ALWAYS)).enumerate() {
            let y = top + row as f32 * ROW * zoom;
            let place = Rect::from_min_max(pos2(rect.left() + 10.0 * zoom, y + 1.0), pos2(rect.right() - 10.0 * zoom, y + (ROW - 2.0) * zoom));
            if !place.intersects(self.rect) {
                continue;
            }
            let own = setting.name == ALWAYS.name;
            let split = place.left() + place.width() * if own { 0.65 } else { 0.45 };
            let painter = ui.painter_at(self.rect);
            painter.text(place.left_center(), Align2::LEFT_CENTER, setting.label, font(12.0), Color32::from_white_alpha(200));
            // What is connected counts instead.
            // Of several pegs, one is still to be chosen.
            if level.links.iter().any(|l| l.to == i && l.value.is_some_and(|v| v.1 == setting.name && ![cmd::PEGS, studio_model::IMAGE].contains(&v.0))) {
                continue;
            }
            let state = now.as_ref().map_or(State::Still, |e| state(e, setting.name));
            let on = always.map(Value::Bool);
            let stored = if own { on.as_ref() } else { node.params.iter().find(|(key, _)| key == setting.name).map(|(_, v)| v) };
            let place = Rect::from_min_max(pos2(split, place.top()), place.max);
            let inner = egui::UiBuilder::new().max_rect(place).id_salt(("setting", id.as_str(), setting.name));
            let mut inner = ui.new_child(inner);
            inner.set_clip_rect(self.rect.intersect(ui.clip_rect()));
            let style = inner.style_mut();
            style.override_font_id = Some(font(12.0));
            style.spacing.interact_size = place.size();
            style.spacing.button_padding = vec2(4.0, 0.0) * zoom;
            let (response, value) = match setting.input {
                Input::Number { default, min, max, speed } => {
                    let animated = now.as_ref().and_then(|e| node.animated(setting.name, When { time: e.frame as f32, now: e.now as f32, looped: e.looped }));
                    let before = animated.or(stored.and_then(|v| v.as_float().ok())).unwrap_or(default);
                    if let Some(effect) = now.as_ref().filter(|_| setting.animates) {
                        // A diamond at the edge shows and changes keyframes.
                        let at = pos2(rect.right() - 6.0 * zoom, place.center().y);
                        let spot = Rect::from_center_size(at, vec2(12.0, 16.0) * zoom);
                        let key = ui.interact(spot.intersect(self.rect), ui.scope_id().with(("key", id.as_str(), setting.name)), Sense::click());
                        if state != State::Still || key.hovered() {
                            paint_state(&painter, at, 4.0 * zoom, state, key.hovered());
                        }
                        let change = key_clicks(&key, scene, effect, setting.name, Now::Number(before));
                        actions.extend(change.map(|t| Action::Change(t.map_err(|e| e.to_string()))));
                        key.on_hover_text(state_hint(state));
                    }
                    if state != State::Still {
                        let color = if state.is_key() { KEYED } else { MOVING };
                        inner.style_mut().visuals.override_text_color = Some(color);
                    }
                    let mut value = before;
                    let drag = egui::DragValue::new(&mut value)
                        .speed(speed)
                        .range(min..=max)
                        .clamp_existing_to_range(false)
                        .max_decimals(if setting.animates { 3 } else { 0 })
                        .update_while_editing(false);
                    (inner.add_sized(place.size(), drag), (value != before).then(|| cmd::set_values(scene, id, &[(setting.name, value)], now.map(|e| e.frame))))
                }
                Input::List => {
                    if let Some(effect) = now.as_ref() {
                        let at = pos2(rect.right() - 6.0 * zoom, place.center().y);
                        let spot = Rect::from_center_size(at, vec2(12.0, 16.0) * zoom);
                        let key = ui.interact(spot.intersect(self.rect), ui.scope_id().with(("key", id.as_str(), setting.name)), Sense::click());
                        paint_state(&painter, at, 4.0 * zoom, state, key.hovered());
                        let list = look.swatches.registry().lists(effect).into_iter().find(|l| l.0 == setting.name).map(|l| l.1).unwrap_or_default();
                        let change = key_clicks(&key, scene, effect, setting.name, Now::List(list));
                        actions.extend(change.map(|t| Action::Change(t.map_err(|e| e.to_string()))));
                        key.on_hover_text(state_hint(state));
                    }
                    continue;
                }
                _ => {
                    inner.style_mut().spacing.icon_width = 14.0 * zoom;
                    inner.style_mut().spacing.icon_width_inner = 8.0 * zoom;
                    if let Input::Switch { .. } = setting.input {
                        // The usual box is hard to see on a node.
                        let widgets = &mut inner.style_mut().visuals.widgets;
                        for look in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
                            look.bg_fill = BACK;
                            look.corner_radius = CornerRadius::same(2);
                            look.bg_stroke = Stroke::new(1.0, WIRE);
                            look.fg_stroke = Stroke::new(2.0 * zoom, BRIGHT);
                        }
                    }
                    let key = egui::Id::unique(("graph", id.as_str(), setting.name));
                    let (mut response, new) = fields::show(&mut inner, picker, scene, Some(id), &look.swatches, setting, stored, key, place.size());
                    if own {
                        response = response.on_hover_text(ALWAYS.hint);
                        let change = new.map(|on| cmd::set_always_active(scene, id, on == Value::Bool(true)).map_err(|e| e.to_string()));
                        actions.extend(change.map(Action::Change));
                    } else if let Some(new) = new {
                        let step = picker.step(ui);
                        let change = cmd::set_param(scene, id, setting.name, new).map_err(|e| e.to_string());
                        actions.push(Action::Change(change.map(|t| if let Some(step) = step { t.merged(&step) } else { t })));
                    }
                    (response, None)
                }
            };
            if response.drag_started() || self.drag.is_none() {
                self.drag = Some(Id::new("drag"));
            }
            if let Some(change) = value {
                let key = self.drag.clone().filter(|_| response.dragged());
                let change = change.map(|t| if let Some(key) = key { t.merged(&key) } else { t });
                actions.push(Action::Change(change.map_err(|e| e.to_string())));
            }
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn rename_box(&mut self, ui: &mut Ui, scene: &Scene, registry: &Registry, id: &Id, header: Rect, font: FontId, actions: &mut Vec<Action>) {
        let Some((_, text, fresh)) = self.renaming.as_mut().filter(|r| r.0 == *id) else { return };
        let original = scene.nodes.get(id).filter(|n| n.name.is_none()).map(|n| level::label(registry, n));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(header.shrink(1.0)).id_salt("rename"));
        child.set_clip_rect(self.rect);
        let mut edit = egui::TextEdit::singleline(text).font(font).margin(vec2(6.0, 1.0)).show(&mut child);
        let response = edit.response.response;
        if std::mem::take(fresh) {
            response.request_focus();
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
            edit.state.cursor.set_char_range(Some(all));
            edit.state.store(ui.ctx(), response.id);
        } else if response.lost_focus() || !response.has_focus() {
            let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
            let name = text.trim().to_string();
            let old = scene.groups.get(id).map(|g| &g.name).or(scene.nodes.get(id).and_then(|n| n.name.as_ref()));
            // Leaving the type as it was doesn't name it.
            let same = original.as_ref() == Some(&name);
            // A node without a name goes by its type again.
            let clears = scene.nodes.get(id).is_some_and(|n| n.name.is_some());
            if !cancelled && (!name.is_empty() || clears) && old != Some(&name) && !same {
                actions.push(Action::Change(cmd::rename(scene, id, &name).map_err(|e| e.to_string())));
            }
            self.renaming = None;
        }
    }

    fn menu(&self, ui: &mut Ui, level: &Level, commands: &mut Vec<Command>) {
        let chosen = self.chosen(level);
        let has = |kind: Kind| level.items.iter().any(|i| i.kind == kind && chosen.contains(i.id));
        let any = !chosen.is_empty();
        let opens = level.items.iter().any(|i| i.inside.is_some() && chosen.contains(i.id));
        let tags: Vec<_> = level.items.iter().filter(|i| chosen.contains(i.id)).map(|i| i.tag).collect();
        let bypassed = any && chosen.iter().all(|id| self.bypassed.contains(id));
        let named = level.items.iter().any(|i| i.kind != Kind::Output && chosen.contains(i.id));
        let mut entry = |ui: &mut Ui, enabled: bool, name: &str, keys: &str, command| {
            if ui.add_enabled(enabled, egui::Button::new(name).shortcut_text(keys)).clicked() {
                commands.push(command);
                ui.close();
            }
        };
        ui.set_min_width(210.0);
        entry(ui, true, "Add...", "Shift+A", Command::Add);
        ui.separator();
        entry(ui, opens, "Look inside", "Tab", Command::Open);
        entry(ui, named, "Rename", "F2", Command::Rename);
        entry(ui, any, "Connect", "F", Command::Connect);
        entry(ui, any, "Duplicate", "Shift+D", Command::Duplicate);
        entry(ui, any, if bypassed { "Stop bypassing" } else { "Bypass" }, "M", Command::Bypass);
        entry(ui, any, "Collapse", "H", Command::Collapse);
        ui.separator();
        let color = tags::row(ui, "T", &tags);
        ui.separator();
        entry(ui, any, "Group", "Ctrl+G", Command::Group);
        entry(ui, has(Kind::Group), "Ungroup", "Ctrl+Alt+G", Command::Ungroup);
        entry(ui, !self.preset && (opens || !level.has_rows), "Save as preset...", "", Command::SavePreset);
        ui.separator();
        entry(ui, any, "Delete", "X", Command::Delete);
        entry(ui, any, "Delete and reconnect", "Ctrl+X", Command::DeleteReconnect);
        ui.separator();
        entry(ui, true, "Organize", "O", Command::Organize);
        entry(ui, true, "Show everything", "Home", Command::ShowAll);
        if let Some(tag) = color {
            commands.push(Command::Color(tag));
            ui.close();
        }
    }

    /// The list of things to add, with a search box.
    fn add_menu(&mut self, ui: &mut Ui, scene: &Scene, registry: &Registry, level: &Level, frame: i32, actions: &mut Vec<Action>) {
        let Some(adding) = &mut self.adding else { return };
        // What the new item has to have, if it is for a wire.
        let wanted = adding.wire.as_ref().map(|w| (w.1, w.2));
        let mut choices: Vec<(Entry, New)> = vec![];
        if wanted.is_none_or(|w| w == (true, PICTURE)) {
            choices.push((Entry::new("Presets", "Drawing"), New::Drawing));
            for (id, preset) in scene.presets.iter().filter(|(id, _)| **id != Preset::drawing_id()) {
                choices.push((Entry::new("Presets", &preset.name), New::Preset(id.clone())));
            }
            choices.push((Entry::new("Media", "Bitmap"), New::Preset(Preset::bitmap_id())));
        }
        // A bitmap is in the list already.
        for kind in registry.types().filter(|t| t.id() != cmd::BITMAP) {
            if wanted.is_none_or(|(back, end)| matching(kind, !back, end.kind).is_some()) {
                choices.push((Entry::of(kind), New::Node(new_node(kind, self.page, frame))));
            }
        }
        let names: Vec<Entry> = choices.iter().map(|c| c.0.clone()).collect();
        match adding.search.show(ui, &names) {
            Answer::Waiting => {}
            Answer::Picked(i) => {
                let adding = self.adding.take().expect("the menu is open");
                let new = choices.swap_remove(i).1;
                let pointer = ui.input(|i| i.pointer.latest_pos()).filter(|p| self.rect.contains(*p)).unwrap_or(adding.search.screen);
                actions.push(Action::Change(self.add(scene, registry, level, adding, new, pointer, frame)));
            }
            Answer::Closed { click } => (self.adding, self.ignore) = (None, click),
        }
    }

    /// Adds something from another panel, where it was dropped or in the middle.
    fn add_item(&mut self, scene: &Scene, registry: &Registry, level: &Level, item: &Item, at: Option<Pos2>, frame: i32) -> Result<Transaction, String> {
        let new = match item {
            Item::Preset(id) if *id == Preset::drawing_id() => New::Drawing,
            Item::Preset(id) => New::Preset(id.clone()),
            // Outside a drawing, it gets one of its own.
            Item::Kind(kind) if kind == cmd::BITMAP && level.has_rows => New::Preset(Preset::bitmap_id()),
            Item::Kind(kind) => {
                let kind = registry.types().find(|t| t.id() == kind).ok_or("This node isn't installed")?;
                New::Node(new_node(kind, self.page, frame))
            }
        };
        let place = at.unwrap_or(self.rect.center());
        let adding = Adding { search: Search::new(place), at: self.to_graph(place), wire: None };
        let change = self.add(scene, registry, level, adding, new, place, frame)?;
        // It is where it belongs already. One that was dropped on a wire still
        // goes into that, as at the end of any other move.
        match &mut self.mode {
            Mode::Move { held, .. } if at.is_some() => *held = true,
            _ => (self.mode, self.step) = (Mode::Nothing, None),
        }
        Ok(change)
    }

    /// Lets the pointer place what was just added, as part of the same step.
    fn place_next(&mut self, pointer: Pos2, change: Transaction) -> Transaction {
        let step = Id::new("step");
        let change = change.merged(&step);
        (self.mode, self.step) = (Mode::Move { from: pointer, held: false }, Some(step));
        change
    }

    #[expect(clippy::too_many_arguments)]
    fn add(&mut self, scene: &Scene, registry: &Registry, level: &Level, adding: Adding, new: New, pointer: Pos2, frame: i32) -> Result<Transaction, String> {
        // Without a wire, it is at the pointer and moves with it.
        let at = match &adding.wire {
            Some((_, back, _)) => on_top(adding.at, vec2(if *back { -WIDTH } else { 0.0 }, -HEADER * 1.5)),
            None => on_top(self.to_graph(pointer), vec2(-WIDTH / 2.0, -HEADER / 2.0)),
        };
        let (change, id) = Self::change(scene, level, |s| {
            // The end of the new item that the wire goes to.
            let end = |back: bool, kind| match &new {
                New::Node(node) => registry.get(&node.kind, node.kind_version).and_then(|t| matching(t, !back, kind)).unwrap_or(PICTURE),
                _ => PICTURE,
            };
            let ends = adding.wire.as_ref().map(|w| end(w.1, w.2.kind));
            // A layer stands for what was made on it.
            let on_layer = |(t, id): (Transaction, Id)| {
                let first = s.with(&t).placed_on(&id).first().map(|p| (*p).clone());
                (t, first.unwrap_or(id))
            };
            let placed = |(t, id): (Transaction, Id)| Ok::<_, cmd::Refused>((t.then(s, |s| cmd::set_positions(s, &[(id.clone(), at)], None))?, id));
            let kind = |node: &Node| registry.get(&node.kind, node.kind_version);
            let drawn = |node: &Node| kind(node).is_some_and(|t| t.in_drawing());
            let (t, id) = match &new {
                // In a drawing, it draws on the same cels as the others.
                New::Node(node) if !level.has_rows && drawn(node) => {
                    placed(cmd::add_part(s, level.group, node.clone())?)?
                }
                // What can have drawings gets a layer. At the end of a wire, it follows
                // what is there instead.
                New::Node(node) if level.has_rows && kind(node).is_some_and(stands_alone) && (adding.wire.is_none() || times_others(registry, node)) => {
                    let (t, [_, id]) = cmd::add_drawn_node(s, level.group, &layer_name(s), frame, node.clone())?;
                    placed((t, id))?
                }
                // In a drawing, there is only one thing that it can be for.
                New::Node(node) if times(registry, node) && adding.wire.is_none() && !level.has_rows && s.drawing_of(level.group).is_some() => {
                    placed(cmd::add_timing(s, level.group, node.clone())?)?
                }
                New::Node(node) => {
                    // The others draw on the frames of the Brush they are connected to.
                    let own = drawn(node).then(|| Id::new("a").to_string());
                    let (t, id) = cmd::add_graph_node(s, level.group, Node { own, ..node.clone() }, at)?;
                    // Something that needs no input shows right away. An effect changes the
                    // whole group, until it is connected to something in it.
                    let makes = registry.get(&node.kind, node.kind_version).is_some_and(|t| t.role() == Role::Source);
                    let shows = adding.wire.is_none() && (makes && level.has_rows || s.with(&t).is_effect(&id));
                    (if shows { t.then(s, |s| cmd::show(s, &id))? } else { t }, id)
                }
                New::Drawing if !level.has_rows => placed(cmd::add_preset(s, level.group, &Preset::drawing_id(), "drawing", frame)?)?,
                New::Drawing => placed(on_layer(cmd::add_drawing_layer(s, level.group, &layer_name(s), frame)?))?,
                New::Preset(preset) => placed(on_layer(cmd::add_preset(s, level.group, preset, &preset_name(s, preset), frame)?))?,
            };
            let t = match (&adding.wire, ends) {
                (Some((other, true, end)), Some(own)) => t.then(s, |s| connect(s, &id, other, (own, *end)))?,
                (Some((other, false, end)), Some(own)) => t.then(s, |s| connect(s, other, &id, (*end, own)))?,
                _ => t,
            };
            Ok((Transaction { label: "Add".into(), ..t }, id))
        })?;
        self.select(id, false);
        Ok(if adding.wire.is_none() { self.place_next(pointer, change) } else { change })
    }
}

/// Something that can be dragged here from another panel.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A type of node, by its ID.
    Kind(String),
    Preset(Id),
}

/// What the graph shows.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub scene: &'a Scene,
    /// The colors of the project, and the node types.
    pub swatches: Swatches<'a>,
    pub frame: i32,
    /// The layer that the tools use.
    pub layer: Option<&'a Id>,
    /// Shown over the graph, where the user is looking.
    pub hint: Option<&'a str>,
}

/// Something to add.
enum New {
    /// A layer with a drawing, made from the usual preset.
    Drawing,
    Preset(Id),
    Node(Node),
}

/// Whether a type of node decides which drawings show. The parts of a drawing only
/// pass that on.
pub fn times(registry: &Registry, node: &Node) -> bool {
    let part = registry.get(&node.kind, node.kind_version).is_some_and(|t| t.in_drawing());
    !part && registry.output_type(node, studio_model::TIMING) == Some(ValueType::Timing)
}

/// Whether a node with drawings passes their timing on, as a Brush does.
pub fn times_others(registry: &Registry, node: &Node) -> bool {
    registry.get(&node.kind, node.kind_version).is_some_and(|t| t.in_drawing()) && registry.output_type(node, studio_model::TIMING) == Some(ValueType::Timing)
}

/// Whether a type of node can be on a layer by itself, with drawings and a timing of
/// its own. One that works with the strokes of another can't, and neither can one
/// without a picture.
pub fn stands_alone(kind: &dyn NodeType) -> bool {
    kind.in_drawing() && kind.role() != Role::Value && kind.inputs().iter().all(|s| s.kind != ValueType::Shapes)
}

/// A name for what is made from a preset.
pub fn preset_name(scene: &Scene, preset: &Id) -> String {
    match scene.presets.get(preset) {
        Some(p) if !p.is_drawing() => {
            let used = |name: &String| scene.groups.values().any(|g| g.name == *name);
            std::iter::once(p.name.clone()).chain((2..).map(|n| format!("{} {n}", p.name))).find(|n| !used(n)).unwrap_or_default()
        }
        _ => layer_name(scene),
    }
}

/// The input or output of a node type that fits a wire of some type.
fn matching(kind: &dyn NodeType, input: bool, wire: ValueType) -> Option<End> {
    let role = kind.role();
    let picture = if input { !matches!(role, Role::Source | Role::Value) } else { role != Role::Value };
    if wire == ValueType::Image && picture {
        return Some(PICTURE);
    }
    // A composite gets the pegs of its own drawing by itself.
    if role == Role::Composite {
        return None;
    }
    let end = |name, kind| End { name: Some(name), kind };
    if input {
        let settings = kind.settings().iter().filter_map(|s| Some(end(s.name, s.input.kind()?)));
        let fits = || kind.inputs().iter().map(|s| end(s.name, s.kind)).chain(settings.clone()).filter(|e| e.kind.accepts(wire));
        fits().find(|e| wire == ValueType::Image && e.kind == ValueType::Peg).or_else(|| fits().next())
    } else {
        kind.outputs().iter().map(|s| end(s.name, s.kind)).find(|e| wire.accepts(e.kind))
    }
}

/// What an input of a composite is wired to, by its place from the front.
fn source(scene: &Scene, level: &Level, item: usize, slot: usize) -> Option<Id> {
    let link = level.items[item].links.get(slot)?;
    Some(scene.wires.get(level.links[*link].wire)?.from.clone())
}

/// Moves an input of a composite to a gap between the others.
fn reorder(scene: &Scene, level: &Level, item: usize, from: &Id, gap: usize) -> Result<Transaction, String> {
    let before = source(scene, level, item, gap);
    cmd::reorder_input(scene, level.items[item].id, from, before.as_ref()).map_err(|e| e.to_string())
}

/// The gap on the other side of the next input. Things on one layer count as one.
fn step_over(scene: &Scene, level: &Level, item: usize, slot: usize, up: bool) -> usize {
    let layer = |slot: usize| source(scene, level, item, slot).and_then(|id| scene.layer_of(&id).cloned());
    let same = |a: usize, b: usize| a == b || layer(a).is_some() && layer(a) == layer(b);
    let count = level.items[item].links.len();
    let mut at = slot;
    let next = |at: usize| if up { at.checked_sub(1) } else { Some(at + 1).filter(|n| *n < count) };
    while let Some(n) = next(at).filter(|n| same(*n, slot)) {
        at = n;
    }
    let Some(other) = next(at) else { return if up { 0 } else { count } };
    at = other;
    while let Some(n) = next(at).filter(|n| same(*n, other)) {
        at = n;
    }
    if up { at } else { at + 1 }
}

/// Connects an output to an input.
fn connect(scene: &Scene, from: &Id, to: &Id, ends: (End, End)) -> Result<Transaction, cmd::Refused> {
    match ends.1.name {
        None => Ok(cmd::connect(scene, from, to, "image")),
        Some(input) => cmd::connect_value(scene, from, ends.0.name.unwrap_or("image"), to, input),
    }
}

/// Which output and input a wire goes between, if it was pulled from one of them
/// to somewhere on the other item. Or why it can't.
fn find_ends(level: &Level, from: usize, to: usize, back: bool, end: End, hit: Option<Hit>) -> Result<(End, End), String> {
    let (a, b) = (&level.items[from], &level.items[to]);
    let exact = match hit {
        Some(Hit::Out(_, end)) if back => Some(end),
        Some(Hit::In(_, end, _)) if !back => Some(end),
        _ => None,
    };
    let taken = |port: &&Port| level.links.iter().any(|l| l.to == to && l.value.is_some_and(|v| v.1 == port.name));
    let ends = if back {
        let any = || if end.kind == ValueType::Image && a.makes_image { Some(PICTURE) } else { a.outputs.iter().find(|p| end.kind.accepts(p.kind)).map(End::of) };
        exact.or_else(any).map(|out| (out, end))
    } else if end == PICTURE && exact.is_none_or(|e| e == PICTURE) && (b.takes_input || !b.inputs.iter().any(|p| p.kind.accepts(end.kind))) {
        check(level, from, to)?;
        Some((end, PICTURE))
    } else {
        // An input without a wire comes first.
        let fits = || b.inputs.iter().filter(|p| p.kind.accepts(end.kind));
        // From a picture without a place for it, the pegs are wanted.
        let peg = || fits().find(|p| end == PICTURE && p.kind == ValueType::Peg && !taken(p));
        let any = || peg().or_else(|| fits().find(|p| !taken(p))).or_else(|| fits().next()).map(End::of);
        exact.or_else(any).map(|input| (end, input))
    };
    let Some((out, input)) = ends else {
        let (title, other) = if back { (&a.title, "gives") } else { (&b.title, "takes") };
        return Err(format!("\"{title}\" has nothing that {other} a {}", end.kind.label()));
    };
    if input.name.is_none() && out.name.is_none() {
        check(level, from, to)?;
    } else if !input.kind.accepts(out.kind) {
        return Err(format!("This is for a {}, and that is a {}", input.kind.label(), out.kind.label()));
    } else if level.feeds(to, from) {
        return Err(cmd::Refused::Loop.to_string());
    }
    Ok((out, input))
}

/// The average position of some items.
fn middle(level: &Level, ids: &[Id]) -> [f32; 2] {
    let at: Vec<[f32; 2]> = level.items.iter().filter(|i| ids.contains(i.id)).map(|i| i.at).collect();
    [0, 1].map(|k| at.iter().map(|p| p[k]).sum::<f32>() / at.len().max(1) as f32)
}

/// Whether one item can feed another, or why not.
fn check(level: &Level, from: usize, to: usize) -> Result<(), String> {
    let (a, b) = (&level.items[from], &level.items[to]);
    if let Some(missing) = [a, b].into_iter().find(|i| i.missing) {
        return Err(cmd::Refused::NotInstalled(missing.title.clone()).to_string());
    }
    if a.kind == Kind::Output {
        return Err("Nothing comes out of the output here".into());
    }
    if !a.makes_image {
        return Err(format!("\"{}\" makes no picture", a.title));
    }
    if !b.takes_input {
        return Err(match b.kind {
            Kind::Group => format!("The group \"{}\" has no input. Look inside it with Tab", b.title),
            _ => format!("\"{}\" has no input", b.title),
        });
    }
    if level.feeds(to, from) {
        return Err("That would make a loop".into());
    }
    Ok(())
}

/// Whether two line segments cross.
fn cross(a: [Pos2; 2], b: [Pos2; 2]) -> bool {
    let side = |l: [Pos2; 2], p: Pos2| (l[1] - l[0]).rot90().dot(p - l[0]);
    side(a, b[0]) * side(a, b[1]) <= 0.0 && side(b, a[0]) * side(b, a[1]) <= 0.0 && a[0] != a[1] && b[0] != b[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Event;
    use studio_model::Editor;

    /// A window with only a graph in it.
    struct Test {
        ctx: egui::Context,
        graph: Graph,
        editor: Editor,
        registry: Registry,
        picker: Picker,
        layer: Option<Id>,
        said: Option<String>,
        node: Option<Id>,
        at_frame: i32,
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

    impl Test {
        /// Layers called a, b and c, from front to back.
        fn new() -> Test {
            let mut editor = Editor::new(Scene::new("Shot", 48));
            editor.set_catalog(Registry::builtin().catalog().into());
            for name in ["c", "b", "a"] {
                let t = cmd::add_drawing_layer(editor.scene(), &Id::root(), name, 0).unwrap().0;
                editor.apply(t).unwrap();
            }
            let mut test = Test {
                ctx: egui::Context::default(),
                graph: Graph::new(),
                editor,
                registry: Registry::builtin(),
                picker: Picker::default(),
                layer: None,
                said: None,
                node: None,
                at_frame: 0,
                time: 0.0,
                texts: vec![],
            };
            test.frame(vec![Event::PointerMoved(pos2(5.0, 595.0))], Modifiers::NONE);
            test.frame(vec![], Modifiers::NONE);
            test
        }

        fn frame(&mut self, events: Vec<Event>, modifiers: Modifiers) {
            self.time += 0.5;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 600.0)));
            let events = std::iter::once(Event::ModifiersChanged(modifiers)).chain(events).collect();
            let mut input = egui::RawInput { screen_rect, events, time: Some(self.time), ..Default::default() };
            if self.graph.has_keys() && self.ctx.memory(|m| m.focused().is_none()) {
                self.graph.take_tab(&mut input);
            }
            let mut actions = vec![];
            let scene = self.editor.scene().clone();
            let frame = self.at_frame;
            let mut output = self.ctx.clone().run_ui(input, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    let (models, images) = Default::default();
                    let swatches = Swatches::new(&self.registry, &models, &images);
                    let look = Look { scene: &scene, swatches, frame, layer: self.layer.as_ref(), hint: None };
                    actions.extend(self.graph.ui(ui, look, &mut self.picker));
                });
            });
            output.textures_delta.clear();
            self.texts.clear();
            output.shapes.iter().for_each(|s| texts(&s.shape, &mut self.texts));
            for action in actions {
                match action {
                    Action::Change(Ok(t)) => {
                        if let Err(e) = self.editor.apply(t) {
                            self.said = Some(e.to_string());
                        }
                    }
                    Action::Change(Err(e)) | Action::Say(e) => self.said = Some(e),
                    Action::Layer(id) => self.layer = Some(id),
                    Action::Node(id) => self.node = id,
                    Action::Bypass | Action::SavePreset(_) => {}
                }
            }
        }

        fn key(&mut self, modifiers: Modifiers, key: Key) {
            let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            self.frame(vec![event(true)], modifiers);
            self.frame(vec![event(false)], Modifiers::NONE);
            self.frame(vec![], Modifiers::NONE);
        }
        fn drag(&mut self, from: Pos2, to: Pos2, button: PointerButton, modifiers: Modifiers) {
            let press = |pos, pressed| Event::PointerButton { pos, button, pressed, modifiers };
            self.frame(vec![Event::PointerMoved(from)], modifiers);
            self.frame(vec![press(from, true)], modifiers);
            for i in 1..=8 {
                self.frame(vec![Event::PointerMoved(from + (to - from) * i as f32 / 8.0)], modifiers);
            }
            self.frame(vec![press(to, false)], modifiers);
            self.frame(vec![], Modifiers::NONE);
        }
        fn click(&mut self, at: Pos2, modifiers: Modifiers) {
            self.drag(at, at, PointerButton::Primary, modifiers);
        }

        fn look<T>(&mut self, f: impl FnOnce(&Graph, &Level) -> T) -> T {
            let scene = self.editor.scene().clone();
            let group = self.graph.group(&scene).unwrap();
            f(&self.graph, &Level::new(&scene, &self.registry, group, 0, Options { collapsed: &self.graph.collapsed, organize: self.graph.organize, hide_inactive: self.graph.hide_inactive }))
        }
        /// Titles, where the first drawing on a layer goes by the layer's name.
        fn title(item: &level::Item) -> String {
            item.title.strip_suffix("-1").unwrap_or(&item.title).to_string()
        }
        /// Where an item's title, output or input is on the screen.
        fn at(&mut self, title: &str, part: char) -> Pos2 {
            self.look(|graph, level| {
                let i = level.items.iter().position(|i| Self::title(i) == title).unwrap_or_else(|| panic!("no {title}"));
                match part {
                    'o' => graph.to_screen(level.start(i)),
                    'i' => graph.to_screen(level.end(i, 0)),
                    _ => graph.to_screen(on_top(level.items[i].at, vec2(40.0, 10.0))),
                }
            })
        }
        /// What feeds each item, front to back. What goes to the output through
        /// the composite counts as going to the output.
        fn wires(&mut self) -> String {
            self.look(|_, level| {
                let from = |i: &level::Item| i.links.iter().map(|l| Self::title(&level.items[level.links[*l].from])).collect::<Vec<_>>().join("+");
                let shown = level.items.iter().filter(|i| !i.links.is_empty() && from(i) != "Composite");
                let mut all: Vec<_> = shown.map(|i| format!("{}={}", Self::title(i), from(i)).replace("Composite=", "Output=")).collect();
                all.sort();
                all.join(" ")
            })
        }
        fn selected(&mut self) -> String {
            self.look(|graph, level| {
                level.items.iter().filter(|i| graph.selected.contains(i.id)).map(Self::title).collect::<Vec<_>>().join("+")
            })
        }
        /// Adds something with the search box, and leaves it where the pointer is.
        fn add(&mut self, at: Pos2, name: &str) {
            self.frame(vec![Event::PointerMoved(at)], Modifiers::NONE);
            self.key(Modifiers::SHIFT, Key::A);
            self.frame(vec![Event::Text(name.into())], Modifiers::NONE);
            self.key(Modifiers::NONE, Key::Enter);
            self.click(at, Modifiers::NONE);
        }
    }

    const NONE: Modifiers = Modifiers::NONE;
    const LEFT: PointerButton = PointerButton::Primary;

    #[test]
    fn wires_can_be_pulled_moved_cut_and_dropped() {
        let mut t = Test::new();
        assert_eq!(t.wires(), "Output=a+b+c");
        t.add(pos2(120.0, 520.0), "opa");
        assert_eq!(t.wires(), "Output=Opacity Output=a+b+c", "a new effect changes everything");
        t.key(NONE, Key::Home);

        let (from, to) = (t.at("b", 'o'), t.at("Opacity", 'i'));
        t.drag(from, to, LEFT, NONE);
        assert_eq!(t.wires(), "Opacity=b Output=a+Opacity+c");
        // Anywhere on a node will do. It has one input, so b goes back.
        let (from, to) = (t.at("a", 'o'), t.at("Opacity", 't'));
        t.drag(from, to, LEFT, NONE);
        assert_eq!(t.wires(), "Opacity=a Output=Opacity+b+c");
        t.editor.undo();
        // Taking the wire off an effect puts its source back.
        let from = t.at("Opacity", 'i');
        t.drag(from, pos2(880.0, 560.0), LEFT, NONE);
        assert!(t.wires().contains("a+b+"), "{}", t.wires());
        t.editor.undo();
        // Taking the front wire off the composite moves it, or removes it.
        assert_eq!(t.wires(), "Opacity=b Output=a+Opacity+c");
        let from = t.at("Composite", 'i');
        t.drag(from, pos2(880.0, 560.0), LEFT, NONE);
        assert_eq!(t.wires(), "Opacity=b Output=Opacity+c");

        // The output has one input, so connecting something replaces it.
        let (from, to) = (t.at("c", 'o'), t.at("Output", 't'));
        t.drag(from, to, LEFT, NONE);
        t.look(|_, l| assert!(l.items[0].links.len() == 1 && l.items[l.links[l.items[0].links[0]].from].title == "c-1"));
        t.editor.undo();

        // Things without an input, and loops, are refused with a reason.
        let (from, to) = (t.at("b", 'o'), t.at("c", 't'));
        t.drag(from, to, LEFT, NONE);
        assert_eq!(t.said.take().unwrap(), "\"c-1\" has no input");
        let from = t.at("Opacity", 'o');
        t.drag(from, pos2(870.0, 40.0), LEFT, NONE);
        assert!(t.graph.adding.is_some());
        t.frame(vec![Event::Text("trans".into())], NONE);
        t.key(NONE, Key::Enter);
        assert_eq!(t.wires(), "Opacity=b Output=Transform+c Transform=Opacity");
        t.key(NONE, Key::Home);
        let (from, to) = (t.at("Transform", 'o'), t.at("Opacity", 'i') + vec2(60.0, 0.0));
        t.drag(from, to, LEFT, NONE);
        assert_eq!(t.said.take().unwrap(), "That would make a loop");

        let x = (t.at("b", 'o').x + t.at("Opacity", 'i').x) / 2.0;
        t.drag(pos2(x, 80.0), pos2(x, 590.0), PointerButton::Secondary, Modifiers::COMMAND);
        assert!(!t.wires().contains("Opacity=b"), "{}", t.wires());
    }

    #[test]
    fn shortcuts_work_like_in_blender() {
        let mut t = Test::new();
        let start = t.editor.scene().clone();
        let place = |t: &mut Test, name: &str| t.look(|_, l| l.items.iter().find(|i| Test::title(i) == name).unwrap().at);
        // Moving with the mouse, and with G.
        let (a, before) = (t.at("a", 't'), place(&mut t, "a"));
        t.drag(a, a - vec2(30.0, 20.0), LEFT, NONE);
        let after = place(&mut t, "a");
        let zoom = t.graph.zoom;
        assert!((before[0] - after[0] - 30.0 / zoom).abs() < 0.1 && (before[1] - after[1] - 20.0 / zoom).abs() < 0.1);
        t.key(NONE, Key::G);
        t.frame(vec![Event::PointerMoved(pos2(300.0, 300.0))], NONE);
        t.key(NONE, Key::Escape);
        assert_eq!(place(&mut t, "a"), after);
        t.editor.undo();
        assert_eq!(*t.editor.scene(), start);

        // Grouping also groups the rows, and the group is ready to be named.
        let (a, b) = (t.at("a", 't'), t.at("b", 't'));
        t.click(a, NONE);
        t.click(b, Modifiers::SHIFT);
        assert_eq!(t.selected(), "a+b");
        t.key(Modifiers::COMMAND, Key::G);
        t.frame(vec![Event::Text("arms".into())], NONE);
        t.key(NONE, Key::Enter);
        assert_eq!((t.wires(), t.selected()), ("Output=arms+c".into(), "arms".into()));
        t.key(NONE, Key::Tab);
        assert_eq!(t.wires(), "Output=a+b");
        // Into a drawing. What is in it can be grouped and deleted like anything.
        let a = t.at("a", 't');
        t.click(a, NONE);
        assert_eq!(t.layer.as_ref().map(|id| t.editor.scene().layers[id].name.clone()), Some("a".into()));
        t.key(NONE, Key::Tab);
        assert_eq!(t.wires(), "Output=Brush+Sketch+Fill");
        t.key(NONE, Key::A);
        t.key(NONE, Key::X);
        assert_eq!((t.wires(), t.said.take()), (String::new(), None));
        t.editor.undo();
        t.frame(vec![], NONE);
        let fill = t.at("Fill", 't');
        t.click(fill, NONE);
        t.key(Modifiers::COMMAND, Key::G);
        t.key(NONE, Key::Enter);
        assert_eq!((t.wires(), t.said.take()), ("Output=Brush+Sketch+group 1".into(), None));
        t.editor.undo();
        t.frame(vec![], NONE);
        t.key(Modifiers::COMMAND, Key::Tab);
        assert_eq!(t.wires(), "Output=a+b");
        t.key(Modifiers::COMMAND, Key::Tab);
        t.key(Modifiers::COMMAND.plus(Modifiers::ALT), Key::G);
        assert_eq!((t.wires(), t.selected()), ("Output=a+b+c".into(), "a+b".into()));

        // An effect dropped on a wire goes into it. Ctrl+X takes it out again.
        t.key(Modifiers::ALT, Key::A);
        assert_eq!(t.selected(), "");
        let middle = t.at("b", 'o') + (t.at("Composite", 'i') - t.at("b", 'o')) * 0.3;
        t.add(middle, "opa");
        assert_eq!(t.wires(), "Opacity=b Output=a+Opacity+c");
        assert_eq!(t.selected(), "Opacity");
        t.key(NONE, Key::M);
        assert_eq!(t.graph.bypassed.len(), 1);
        // Adding and placing it was one step.
        let with = t.editor.scene().clone();
        t.editor.undo();
        t.frame(vec![], NONE);
        assert_eq!(t.wires(), "Output=a+b+c");
        t.editor.redo();
        assert_eq!(*t.editor.scene(), with);
        let at = t.at("Opacity", 't');
        t.key(NONE, Key::Home);
        t.frame(vec![Event::PointerMoved(at)], NONE);
        let at = t.at("Opacity", 't');
        t.click(at, NONE);
        t.frame(vec![Event::Cut], Modifiers::COMMAND);
        t.frame(vec![], NONE);
        assert_eq!(t.wires(), "Output=a+b+c");

        let c = t.at("c", 't');
        t.click(c, NONE);
        t.key(Modifiers::SHIFT, Key::D);
        t.click(pos2(200.0, 560.0), NONE);
        assert_eq!((t.wires(), t.selected()), ("Output=a+b+c copy+c".into(), "c copy".into()));
        t.key(NONE, Key::Delete);
        assert_eq!(t.wires(), "Output=a+b+c");
        t.key(NONE, Key::O);
        assert!(t.look(|_, l| !l.placed));
        t.key(NONE, Key::B);
        t.drag(pos2(1.0, 40.0), pos2(890.0, 590.0), LEFT, NONE);
        assert_eq!(t.selected(), "Output+a+b+c+Composite");
        t.key(NONE, Key::H);
        assert_eq!(t.graph.collapsed.len(), 5);
    }

    #[test]
    fn nodes_on_one_layer_all_show_and_go_by_their_own_names() {
        let mut t = Test::new();
        let layer = |t: &Test, name: &str| t.editor.scene().layers.iter().find(|(_, l)| l.name == name).unwrap().0.clone();
        let a = layer(&t, "a");
        // A second drawing, and a layer with two effects.
        let change = cmd::add_drawing(t.editor.scene(), &a, 10).unwrap().0;
        t.editor.apply(change).unwrap();
        let (change, fx) = cmd::add_layer(t.editor.scene(), &Id::root(), "effects").unwrap();
        t.editor.apply(change).unwrap();
        for (kind, frame) in [("core.blur", 0), ("core.opacity", 20)] {
            let change = cmd::add_node(t.editor.scene(), &fx, Node::new(kind), frame, 10).unwrap().0;
            t.editor.apply(change).unwrap();
        }
        t.frame(vec![], NONE);
        let all = t.look(|_, l| l.items.iter().map(|i| (i.title.clone(), i.layer.map(String::from), i.active)).collect::<Vec<_>>());
        let on = |title: &str, layer: &str, active| (title.to_string(), Some(layer.to_string()), active);
        assert_eq!(all[1..7], [on("Fast blur", "effects", true), on("Opacity", "effects", false), on("a-1", "a", true), on("a-2", "a", false), on("b-1", "b", true), on("c-1", "c", true)]);

        // Each has its own wires. The bar at the top is in front of what is under it.
        t.drag(pos2(800.0, 300.0), pos2(800.0, 340.0), PointerButton::Middle, NONE);
        let (from, to) = (t.at("b", 'o'), t.at("Opacity", 'i'));
        t.drag(from, to, LEFT, NONE);
        assert!(t.wires().contains("Opacity=b") && !t.wires().contains("blur=b"), "{}", t.wires());
        // Selecting one selects its layer, and tells which node it is.
        t.key(NONE, Key::Home);
        let at = t.at("Opacity", 't');
        t.click(at, NONE);
        let opacity = t.editor.scene().placed_on(&fx)[1].clone();
        assert_eq!((t.layer.clone(), t.node.clone()), (Some(fx.clone()), Some(opacity.clone())));
        // Effects can have names too. Without one, they go by their type.
        for (name, shown) in [("ghost", "ghost"), (" ", "Opacity")] {
            t.key(NONE, Key::F2);
            t.frame(vec![Event::Text(name.into())], NONE);
            t.key(NONE, Key::Enter);
            assert_eq!(t.selected(), shown);
        }
        assert_eq!(t.editor.scene().nodes[&opacity].name, None);

        // On another frame, the selection follows what the layer shows there.
        let at = t.at("a", 't');
        t.click(at, NONE);
        assert_eq!((t.selected(), t.layer.clone()), ("a".into(), Some(a.clone())));
        t.at_frame = 10;
        t.frame(vec![], NONE);
        assert_eq!(t.selected(), "a-2");
        t.key(NONE, Key::Tab);
        let inside = |t: &Test| t.graph.path.last().map(|g| t.editor.scene().groups[g].name.clone());
        assert_eq!(inside(&t), Some("a-2".into()));
        let stroke = t.at("Fill", 't');
        t.click(stroke, NONE);
        t.at_frame = 0;
        t.frame(vec![], NONE);
        assert_eq!((inside(&t), t.selected()), (Some("a-1".into()), "Fill".into()));
        // But another node of the layer can be looked at on any frame.
        t.key(Modifiers::COMMAND, Key::Tab);
        let at = t.at("a-2", 't');
        t.click(at, NONE);
        t.at_frame = 1;
        t.frame(vec![], NONE);
        assert_eq!(t.selected(), "a-2");

        // Deleting one leaves the other, and the layer.
        t.key(NONE, Key::X);
        assert_eq!(t.editor.scene().placed_on(&a).len(), 1);
        assert!(t.editor.scene().layers.contains_key(&a));
    }

    #[test]
    fn an_effect_can_go_between_the_composite_and_the_output() {
        let mut t = Test::new();
        let at = t.at("Composite", 'o') + (t.at("Output", 'i') - t.at("Composite", 'o')) * 0.5;
        // The header doesn't cover the wire, but it is close.
        t.add(at + vec2(0.0, 17.0), "opa");
        // The composite itself counts as the output here.
        assert_eq!(t.wires(), "Output=Opacity Output=a+b+c");
        // New layers still go to the composite.
        let new = cmd::add_drawing_layer(t.editor.scene(), &Id::root(), "d", 0).unwrap().0;
        t.editor.apply(new).unwrap();
        t.look(|_, l| assert_eq!(l.items.iter().find(|i| i.title == "Composite").unwrap().links.len(), 4));
    }

    #[test]
    fn inputs_of_a_composite_are_dragged_into_order() {
        let mut t = Test::new();
        let rows = |t: &Test| {
            let s = t.editor.scene();
            s.groups[&Id::root()].rows.iter().map(|r| s.layers[r].name.clone()).collect::<Vec<_>>().join("")
        };
        let row = |t: &mut Test, slot: usize, x: f32| {
            t.look(|graph, level| {
                let i = level.items.iter().position(|i| i.title == "Composite").unwrap();
                let rect = graph.input_rect(level, i, slot);
                pos2(rect.left() + rect.width() * x, rect.center().y)
            })
        };
        // The last one to the front. The timeline follows.
        let (from, to) = (row(&mut t, 2, 0.4), row(&mut t, 0, 0.4) - vec2(0.0, 9.0));
        t.drag(from, to, LEFT, NONE);
        assert_eq!((t.wires(), rows(&t)), ("Output=c+a+b".into(), "cab".into()));
        // It is one step, and the composite itself stayed where it was.
        t.look(|_, l| assert!(!l.placed));
        t.editor.undo();
        t.frame(vec![], NONE);
        assert_eq!(t.wires(), "Output=a+b+c");
        // Letting go where it was changes nothing.
        let from = row(&mut t, 1, 0.4);
        t.drag(from, from + vec2(10.0, 2.0), LEFT, NONE);
        assert_eq!((t.wires(), t.editor.undo_label().unwrap_or_default() == "Reorder"), ("Output=a+b+c".into(), false));

        // The arrows show under the pointer.
        let place = row(&mut t, 0, 1.0) - vec2(18.0, 0.0) * t.graph.zoom;
        t.frame(vec![Event::PointerMoved(place)], NONE);
        let click = |t: &mut Test, modifiers: Modifiers| {
            let press = |pressed| Event::PointerButton { pos: place, button: LEFT, pressed, modifiers };
            t.frame(vec![press(true)], modifiers);
            t.frame(vec![press(false)], modifiers);
            t.frame(vec![], NONE);
        };
        click(&mut t, NONE);
        assert_eq!(t.wires(), "Output=b+a+c");
        click(&mut t, Modifiers::SHIFT);
        assert_eq!(t.wires(), "Output=a+c+b");

        // Dragging the end of a wire to another place does the same, and a new
        // wire goes in where it is dropped.
        let (from, to) = (t.at("Composite", 'i'), row(&mut t, 2, 0.0) + vec2(4.0, 9.0));
        t.drag(from, to, LEFT, NONE);
        assert_eq!((t.wires(), rows(&t)), ("Output=c+b+a".into(), "cba".into()));
        t.add(pos2(120.0, 540.0), "clouds");
        assert_eq!(t.wires(), "Output=c+b+a+Clouds");
        t.key(NONE, Key::Home);
        let (from, to) = (row(&mut t, 3, 0.4), row(&mut t, 1, 0.4) + vec2(0.0, 8.0));
        t.drag(from, to, LEFT, NONE);
        assert_eq!((t.wires(), rows(&t)), ("Output=c+b+Clouds+a".into(), "cba".into()));
    }

    #[test]
    fn things_from_the_library_are_dropped_into_the_graph() {
        let mut t = Test::new();
        let drop = |t: &mut Test, item: Item, at: Pos2| {
            t.frame(vec![Event::PointerMoved(at)], NONE);
            let press = |pressed| Event::PointerButton { pos: pos2(5.0, 10.0), button: LEFT, pressed, modifiers: NONE };
            t.frame(vec![Event::PointerMoved(pos2(5.0, 10.0)), press(true)], NONE);
            egui::DragAndDrop::set_payload(&t.ctx, item);
            t.frame(vec![Event::PointerMoved(at)], NONE);
            t.frame(vec![Event::PointerButton { pos: at, button: LEFT, pressed: false, modifiers: NONE }], NONE);
            t.frame(vec![], NONE);
            t.frame(vec![], NONE);
        };
        // On a wire, an effect goes into it. Adding it is one step.
        let before = t.editor.scene().clone();
        let at = t.at("b", 'o') + (t.at("Composite", 'i') - t.at("b", 'o')) * 0.3;
        drop(&mut t, Item::Kind("core.opacity".into()), at);
        assert_eq!(t.wires(), "Opacity=b Output=a+Opacity+c", "{:?}", t.said);
        assert!(matches!(t.graph.mode, Mode::Nothing));
        t.editor.undo();
        assert_eq!(*t.editor.scene(), before);
        t.frame(vec![], NONE);
        drop(&mut t, Item::Preset(Preset::drawing_id()), pos2(120.0, 500.0));
        assert_eq!(t.wires(), "Output=layer 1+a+b+c");
        // Without a place, it goes where there is room.
        t.graph.want(Item::Kind("core.clouds".into()));
        t.frame(vec![], NONE);
        t.frame(vec![], NONE);
        assert_eq!(t.wires(), "Output=layer 1+a+b+c+Clouds");
        t.graph.want(Item::Kind("core.fill".into()));
        t.frame(vec![], NONE);
        t.frame(vec![], NONE);
        // A Fill is a node like any other.
        assert_eq!((t.wires(), t.said.take()), ("Output=Fill+layer 1+a+b+c+Clouds".into(), None));
        assert_eq!(t.editor.scene().nodes[t.node.as_ref().unwrap()].kind, "core.fill");
    }

    #[test]
    fn every_node_can_be_added() {
        let kinds: Vec<String> = Test::new().registry.types().map(|t| t.id().to_string()).collect();
        for kind in kinds {
            let mut t = Test::new();
            let count = |t: &Test| t.editor.scene().nodes.values().filter(|n| n.kind == kind).count();
            let before = count(&t);
            t.graph.want(Item::Kind(kind.clone()));
            t.frame(vec![], NONE);
            assert_eq!((count(&t), t.said.take()), (before + 1, None), "{kind}");
            assert!(t.editor.problems().is_empty());
        }
    }

    #[test]
    fn brushes_and_the_like_go_anywhere_as_often_as_wanted() {
        let mut t = Test::new();
        // A Brush gets a layer, but no group around it.
        t.add(pos2(120.0, 520.0), "brush");
        assert_eq!(t.wires(), "Output=Brush+a+b+c");
        let brush = t.node.clone().unwrap();
        assert!(t.editor.scene().layer_of(&brush).is_some() && t.editor.scene().nodes[&brush].drawing.is_some());
        // So does a Fill, which can have drawings of its own. It shows those of a Brush
        // once it is connected to one, and then it needs no layer.
        t.add(pos2(120.0, 540.0), "fill");
        let fill = t.node.clone().unwrap();
        assert!(t.editor.scene().layer_of(&fill).is_some() && t.editor.scene().follows(&fill, 0).is_none());
        t.editor.apply(cmd::connect_value(t.editor.scene(), &brush, studio_model::TIMING, &fill, studio_model::TIMING).unwrap()).unwrap();
        assert_eq!(t.editor.scene().follows(&fill, 0).map(|f| f.0), t.editor.scene().layer_of(&brush));
        assert_eq!(t.editor.scene().layer_of(&fill), None);
        t.frame(vec![], NONE);
        assert_eq!(t.wires(), "Output=Brush+a+b+c+Fill");
        // Inside a drawing, there can be more of each, with strokes of their own.
        let inside = t.at("a", 't');
        t.click(inside, NONE);
        t.key(NONE, Key::Tab);
        for (text, title) in [("sketch", "Sketch 2"), ("fill", "Fill 2"), ("brush", "Brush 2"), ("brush", "Brush 3")] {
            t.add(pos2(120.0, 520.0), text);
            assert_eq!((t.selected(), t.said.take()), (title.into(), None));
        }
        // So can presets.
        t.graph.want(Item::Preset(Preset::drawing_id()));
        t.frame(vec![], NONE);
        assert_eq!((t.selected(), t.said.take()), ("drawing".into(), None));
        assert!(t.editor.problems().is_empty());
    }

    #[test]
    fn things_are_tagged_with_a_key() {
        let mut t = Test::new();
        let a = t.at("a", 't');
        t.click(a, NONE);
        let tagged = |t: &mut Test| t.look(|_, l| l.items.iter().filter(|i| i.tag.is_some()).map(|i| i.title.clone()).collect::<Vec<_>>().join(", "));
        assert_eq!(tagged(&mut t), "");
        t.key(NONE, Key::T);
        assert_eq!(tagged(&mut t), "a-1");
        // The drawing starts with its Brush. Another node can take over.
        t.key(NONE, Key::Tab);
        assert_eq!(tagged(&mut t), "Brush");
        t.key(NONE, Key::A);
        t.key(NONE, Key::T);
        assert_eq!(tagged(&mut t).matches(',').count(), 4);
        t.key(NONE, Key::T);
        assert_eq!(tagged(&mut t), "");
        // It gives the color that was picked last, and leaves other tags alone.
        let colors = |t: &mut Test| t.look(|_, l| l.items.iter().filter_map(|i| i.tag).collect::<Vec<_>>());
        tags::remember(&t.ctx, Tag::Grape);
        t.key(NONE, Key::Tab);
        t.click(a, NONE);
        t.key(NONE, Key::T);
        t.key(NONE, Key::T);
        assert_eq!(colors(&mut t), [Tag::Grape]);
        tags::remember(&t.ctx, Tag::Lime);
        t.key(NONE, Key::A);
        t.key(NONE, Key::T);
        let mut all = colors(&mut t);
        all.sort();
        assert!(all.len() > 1 && all.pop() == Some(Tag::Grape) && all.iter().all(|c| *c == Tag::Lime), "{all:?}");
    }

    #[test]
    fn nodes_inside_a_drawing_can_be_renamed_from_the_menu() {
        let mut t = Test::new();
        let inside = t.at("a", 't');
        t.click(inside, NONE);
        t.key(NONE, Key::Tab);
        t.key(NONE, Key::Home);
        for (title, name) in [("Brush", "Lines"), ("Fill", "Colors"), ("Composite", "Everything")] {
            let press = |t: &mut Test, pos: Pos2, button: PointerButton| {
                for pressed in [true, false] {
                    t.frame(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed, modifiers: NONE }], NONE);
                }
                t.frame(vec![], NONE);
                t.frame(vec![], NONE);
            };
            let at = t.at(title, 't');
            press(&mut t, at, PointerButton::Secondary);
            let button = t.texts.iter().find(|x| x.0 == "Rename").unwrap().1;
            press(&mut t, button, LEFT);
            t.frame(vec![Event::Text(name.into())], NONE);
            t.key(NONE, Key::Enter);
            t.look(|_, level| assert!(level.items.iter().any(|i| i.title == name), "{name}"));
            t.time += 1.0;
        }
        assert!(t.editor.problems().is_empty());
    }

    #[test]
    fn a_drawing_gives_its_pegs_to_other_nodes() {
        let mut t = Test::new();
        let layer = t.editor.scene().groups[&Id::root()].rows[0].clone();
        let cel = t.editor.scene().cel_at(&layer, 0).unwrap().clone();
        let pegs = ["elbow", "hand"].map(|n| studio_model::Peg { name: n.into(), at: [0.0; 2], extra: vec![] }).to_vec();
        t.editor.apply(cmd::edit_art(t.editor.scene(), &cel, "", |a| a.pegs = pegs).unwrap()).unwrap();
        t.add(pos2(120.0, 520.0), "get peg");
        t.key(NONE, Key::Home);
        // They come with the picture, so there is no other output for them.
        t.look(|_, level| assert!(level.items.iter().all(|i| i.outputs.iter().all(|p| p.name != cmd::PEGS))));
        let get = t.editor.scene().nodes.iter().find(|(_, n)| n.kind == "core.getPeg").unwrap().0.clone();
        let kinds = |t: &Test| t.editor.scene().wires.values().filter(|w| w.to == get).map(|w| format!("{} {}", w.output, w.socket)).collect::<Vec<_>>();
        // On its socket, or anywhere on the node.
        for part in ["peg", "body"] {
            let (from, to) = (t.at("a", 'o'), t.at("Get Peg", 't'));
            let to = t.look(|graph, level| {
                let i = level.find(&get).unwrap();
                if part == "peg" { graph.to_screen(level.port(i, level.items[i].inputs.iter().find(|p| p.name == "peg").unwrap(), false)) } else { to }
            });
            t.drag(from, to, LEFT, NONE);
            assert_eq!((kinds(&t), t.said.take()), (vec!["image peg".to_string()], None), "{part}");
            // The list of pegs is still there, to choose another one.
            t.frame(vec![], NONE);
            assert!(t.texts.iter().any(|x| x.0.ends_with("/ elbow")), "{:?}", t.texts);
            let wire = t.editor.scene().wires.iter().find(|(_, w)| w.to == get).unwrap().0.clone();
            t.editor.apply(cmd::disconnect(t.editor.scene(), &wire).unwrap()).unwrap();
            assert_eq!(kinds(&t), Vec::<String>::new());
        }
        // Choosing one without a picture uses the place in the finished picture.
        t.editor.apply(cmd::set_param(t.editor.scene(), &get, "peg", cmd::peg_reference(&layer, "elbow")).unwrap()).unwrap();
        let uses = |t: &Test| {
            let node = t.editor.scene().nodes.values().find(|n| n.kind == "core.getPeg").unwrap().clone();
            node.params.iter().find_map(|(_, v)| cmd::read_peg_reference(v))
        };
        assert_eq!((uses(&t), t.said.take()), (Some((layer, "elbow".into())), None));
        t.look(|_, level| {
            let link = level.links.iter().find(|l| l.value.is_some()).unwrap();
            assert!(!link.crossing && level.carries(link) == ValueType::Pegs);
            let i = level.links.iter().position(|l| l == link).unwrap();
            assert_eq!(level.ends(i).0, level.start(link.from));
        });
        // Inside, they go to the composite, which has them for what is outside.
        let inside = t.at("a", 't');
        t.click(inside, NONE);
        t.key(NONE, Key::Tab);
        t.key(NONE, Key::Home);
        let wires = |t: &mut Test| {
            t.look(|_, level| {
                let pegs = level.links.iter().filter(|l| level.carries(l) == ValueType::Pegs);
                let mut all: Vec<_> = pegs.map(|l| format!("{} > {}", level.items[l.from].title, level.items[l.to].title)).collect();
                all.sort();
                all.join(", ")
            })
        };
        assert_eq!(wires(&mut t), "Composite > Get Peg, Drawing Pegs > Composite");
        // Without that, nothing gets them, until they are connected again.
        let end = |t: &mut Test, title: &str, out: bool| {
            t.look(|graph, level| {
                let i = level.items.iter().position(|i| i.title == title).unwrap();
                let ports = if out { &level.items[i].outputs } else { &level.items[i].inputs };
                graph.to_screen(level.port(i, ports.iter().find(|p| p.name == cmd::PEGS).unwrap(), out))
            })
        };
        let composite = end(&mut t, "Composite", false);
        t.drag(composite, pos2(composite.x, 590.0), LEFT, NONE);
        assert_eq!((wires(&mut t), uses(&t).is_some()), (String::new(), true));
        let (peg, composite) = (end(&mut t, "Drawing Pegs", true), end(&mut t, "Composite", false));
        t.drag(peg, composite, LEFT, NONE);
        assert_eq!(t.said.take(), None);
        assert_eq!(wires(&mut t), "Composite > Get Peg, Drawing Pegs > Composite");
        // Taking it away from what uses it leaves nothing to follow.
        let wire = t.editor.scene().wires.iter().find(|(_, w)| w.output == cmd::PEGS && w.socket == "peg").unwrap().0.clone();
        t.editor.apply(cmd::disconnect(t.editor.scene(), &wire).unwrap()).unwrap();
        assert_eq!(uses(&t), None);
    }

    #[test]
    fn something_that_needs_no_input_shows_behind_the_rest() {
        let mut t = Test::new();
        t.add(pos2(120.0, 520.0), "clouds");
        assert_eq!(t.wires(), "Output=a+b+c+Clouds");
        // Pulled out of an input, it only goes there.
        t.key(NONE, Key::Home);
        t.add(pos2(120.0, 60.0), "set opa");
        t.key(NONE, Key::Home);
        let from = t.look(|graph, level| {
            let i = level.items.iter().position(|i| i.title == "Set Opacity").unwrap();
            graph.to_screen(level.port(i, &level.items[i].inputs[0], false))
        });
        t.drag(from, pos2(870.0, 40.0), LEFT, NONE);
        t.frame(vec![Event::Text("gradient".into())], NONE);
        t.key(NONE, Key::Enter);
        assert_eq!(t.wires(), "Output=Set Opacity Output=a+b+c+Clouds");
        assert!(t.editor.scene().wires.values().any(|w| w.socket == studio_model::MATTE));
    }

    #[test]
    fn connecting_several_things_makes_a_composite() {
        let mut t = Test::new();
        for name in ["a", "b"] {
            let at = t.at(name, 't');
            t.click(at, Modifiers::SHIFT);
        }
        t.key(NONE, Key::F);
        let feeds = |t: &mut Test| {
            t.look(|_, l| l.items.iter().filter(|i| i.kind == Kind::Composite).map(|i| i.links.len()).collect::<Vec<_>>())
        };
        assert_eq!(feeds(&mut t), [2, 2], "the new one and c, then a and b");
        t.look(|_, l| assert!(!l.placed));
        t.editor.undo();
        t.add(pos2(120.0, 520.0), "opa");
        t.key(NONE, Key::Home);
        for name in ["a", "b"] {
            let at = t.at(name, 't');
            t.click(at, Modifiers::SHIFT);
        }
        t.key(NONE, Key::F);
        assert_eq!(feeds(&mut t), [2, 2]);
        t.look(|_, l| assert_eq!(l.items.iter().find(|i| i.title == "Opacity").unwrap().links.len(), 1));
    }

    #[test]
    fn dragging_a_setting_is_one_step() {
        let mut t = Test::new();
        t.add(pos2(120.0, 420.0), "opa");
        t.key(NONE, Key::Home);
        let node = t.editor.scene().nodes.iter().find(|(_, n)| n.kind == "core.opacity").unwrap().0.clone();
        let before = t.editor.scene().clone();
        let at = t.look(|graph, level| {
            let i = level.find(&node).unwrap();
            graph.to_screen([level.items[i].at[0] + WIDTH * 0.7, level.settings_top(i) + ROW / 2.0])
        });
        t.drag(at, at - vec2(60.0, 0.0), LEFT, NONE);
        let value = |t: &Test| t.editor.scene().nodes[&node].params[0].1.as_float().unwrap();
        assert!((0.6..0.8).contains(&value(&t)), "{}", value(&t));
        t.editor.undo();
        assert_eq!(*t.editor.scene(), before);
    }

    #[test]
    fn values_have_their_own_sockets_and_only_go_where_they_fit() {
        let mut t = Test::new();
        t.add(pos2(120.0, 420.0), "opa");
        t.add(pos2(120.0, 560.0), "time");
        t.key(NONE, Key::Home);
        let port = |t: &mut Test, title: &str, name: &str| {
            t.look(|graph, level| {
                let i = level.items.iter().position(|i| i.title == title).unwrap();
                let item = &level.items[i];
                let out = item.outputs.iter().find(|p| p.name == name);
                let port = out.or(item.inputs.iter().find(|p| p.name == name)).unwrap();
                graph.to_screen(level.port(i, port, out.is_some()))
            })
        };
        let value = |t: &Test| -> Vec<String> {
            // Drawings have some of their own.
            let wires = t.editor.scene().wires.values().filter(|w| !w.is_image() && w.socket != studio_model::TIMING && w.output != cmd::PEGS);
            wires.map(|w| format!("{} to {}", w.output, w.socket)).collect()
        };
        let before = t.wires();
        let (from, to) = (port(&mut t, "Time", "frame"), port(&mut t, "Opacity", "opacity"));
        t.drag(from, to, LEFT, NONE);
        assert_eq!((value(&t), t.wires() == before), (vec!["frame to opacity".to_string()], true));
        // Pulling it off removes it, and the other way round it can be made again.
        let to = port(&mut t, "Opacity", "opacity");
        t.drag(to, pos2(880.0, 560.0), LEFT, NONE);
        assert!(value(&t).is_empty());
        let (from, to) = (port(&mut t, "Opacity", "opacity"), port(&mut t, "Time", "frame"));
        t.drag(from, to, LEFT, NONE);
        assert_eq!(value(&t).len(), 1);
        t.editor.undo();
        // A picture isn't a number, and a number isn't a picture.
        let (from, to) = (t.at("a", 'o'), port(&mut t, "Opacity", "opacity"));
        t.drag(from, to, LEFT, NONE);
        assert_eq!(t.said.take().unwrap(), "This is for a number, and that is a picture");
        let (from, to) = (port(&mut t, "Time", "frame"), t.at("Composite", 't'));
        t.drag(from, to, LEFT, NONE);
        assert!(t.said.take().unwrap().contains("nothing that takes a number"));
        // Letting go of a value on nothing only offers what can take it.
        let from = port(&mut t, "Time", "frame");
        t.drag(from, pos2(870.0, 40.0), LEFT, NONE);
        t.frame(vec![Event::Text("math".into())], NONE);
        t.key(NONE, Key::Enter);
        assert_eq!(value(&t), ["frame to a"]);
        assert_eq!(t.wires(), before);
    }
}
