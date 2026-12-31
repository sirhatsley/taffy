//! The Function Editor: the numbers of nodes as curves over time. Keyframes can
//! be dragged, curves have handles, and a formula can take the place of a curve.
//! The one in Toon Boom Harmony is the reference.

use crate::controls::{KEYED, MOVING, Now, State, Target, ease_menu, ease_name, key_clicks, paint_key, paint_state, state, state_hint};
use crate::graph::label;
use crate::theme;
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Key, Modifiers, Painter, PointerButton, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};
use std::collections::BTreeSet;
use studio_compiler::Registry;
use studio_model::commands::{self as cmd, Point};
use studio_model::expression::{FUNCTIONS, NAMES};
use studio_model::{Block, Ease, Expression, Id, Key as Keyframe, Scene, Side, Transaction, When, handles};

const LIST: f32 = 230.0;
const ROW: f32 = 23.0;
const RULER: f32 = 20.0;
/// How close to something counts as on it, in points.
const REACH: f32 = 9.0;
/// How large a frame and a value of 1 can be, in points.
const ACROSS: std::ops::RangeInclusive<f32> = 0.5..=120.0;
const UP: std::ops::RangeInclusive<f32> = 1e-5..=1e5;

/// Told apart by color, in the list and in the graph.
const COLORS: [Color32; 8] = [
    Color32::from_rgb(255, 122, 122),
    Color32::from_rgb(126, 214, 126),
    Color32::from_rgb(112, 178, 255),
    Color32::from_rgb(255, 196, 92),
    Color32::from_rgb(196, 146, 255),
    Color32::from_rgb(88, 212, 206),
    Color32::from_rgb(255, 148, 206),
    Color32::from_rgb(190, 200, 120),
];

/// Formulas to start from.
const EXAMPLES: &[(&str, &str)] = &[
    ("Up and down", "value + wave(24, 10)"),
    ("Shaky", "value + wiggle(6, 8)"),
    ("Round and round", "value + t * 15"),
    ("Repeat from 0 to 100", "loop(24) * 100"),
    ("There and back, from 0 to 100", "smooth(pingpong(48)) * 100"),
    ("Blink every two seconds", "if(t % 48 < 3, 0, 1)"),
    ("Land with a bounce", "value * bounce(ramp(0, 24))"),
];

/// Something the user asked for.
pub enum Action {
    Change(Result<Transaction, String>),
    Seek(i32),
    /// A node that isn't selected yet.
    Select(Target),
    Say(String),
}

#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub scene: &'a Scene,
    pub registry: &'a Registry,
    /// The node that tools are for.
    pub node: Option<&'a Target>,
    pub frame: i32,
}

/// One number of a node, over time.
struct Function<'a> {
    node: &'a Id,
    name: String,
    label: String,
    keys: &'a [Keyframe],
    /// The block that shows its node, if there is one.
    block: Option<&'a Block>,
    /// The frame of the scene from which that counts.
    origin: i32,
    color: Color32,
    /// What it is on this frame.
    value: f32,
    /// Something in the graph decides it instead.
    wired: bool,
}

impl Function<'_> {
    fn is(&self, id: &(Id, String)) -> bool {
        *self.node == id.0 && self.name == id.1
    }
    fn id(&self) -> (Id, String) {
        (self.node.clone(), self.name.clone())
    }
    fn point(&self, key: &Keyframe) -> Point {
        (self.node.clone(), self.name.clone(), key.frame)
    }
    /// The frame of the scene that its keyframes count from.
    fn start(&self) -> i32 {
        self.block.map_or(0, |b| b.start) + self.origin
    }
    fn at(&self, scene: &Scene, frame: f32) -> f32 {
        let time = frame - self.start() as f32;
        let looped = self.block.and_then(Block::repeats);
        let time = looped.map_or(time, |length| time.rem_euclid(length as f32));
        scene.nodes[self.node].animated(&self.name, When { time, now: frame, looped }).unwrap_or(self.value)
    }
    /// The key whose type counts on a frame of the scene.
    fn governing(&self, frame: i32) -> Option<usize> {
        let local = frame - self.start();
        let local = self.block.and_then(Block::repeats).map_or(local, |length| local.rem_euclid(length));
        self.keys.iter().rposition(|k| k.frame <= local).or((!self.keys.is_empty()).then_some(0))
    }
}

enum Mode {
    Nothing,
    /// Moving the selected keys. It always starts over from the scene as it was,
    /// so keys that are passed on the way aren't lost.
    Keys { scene: Scene, points: Vec<Point>, from: [f32; 2], step: Id },
    Handle { scene: Scene, point: Point, side: Side, step: Id },
    Box { from: Pos2 },
    Scrub,
}

#[derive(Clone, Copy, PartialEq)]
enum Fit {
    All,
    Selected,
}

/// Something in the graph under the pointer. The numbers are for the function
/// and its key.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Handle(usize, usize, Side),
    Key(usize, usize),
    Curve(usize),
}

pub struct Functions {
    /// The frame and the value in the middle.
    center: [f32; 2],
    /// The size of a frame, and of a value of 1.
    zoom: Vec2,
    fit: Option<Fit>,
    /// Functions of the selected node that don't show, and ones of other nodes
    /// that do.
    hidden: BTreeSet<(Id, String)>,
    pinned: BTreeSet<(Id, String)>,
    /// The one that the buttons are for, and that is in front.
    active: Option<(Id, String)>,
    points: BTreeSet<Point>,
    mode: Mode,
    /// The node that was selected when this was last drawn.
    node: Option<Id>,
    others: bool,
    /// A formula that is being typed.
    typing: Option<(Point, String, Id)>,
    /// Makes dragging a number one step.
    step: Option<Id>,
    rect: Rect,
    hovered: bool,
}

impl Default for Functions {
    fn default() -> Functions {
        Functions {
            center: [0.0; 2],
            zoom: vec2(10.0, 1.0),
            fit: Some(Fit::All),
            hidden: BTreeSet::new(),
            pinned: BTreeSet::new(),
            active: None,
            points: BTreeSet::new(),
            mode: Mode::Nothing,
            node: None,
            others: false,
            typing: None,
            step: None,
            rect: Rect::NOTHING,
            hovered: false,
        }
    }
}

/// The block that shows a node, or the drawing that it is in, and its layer. The
/// one on this frame comes first.
fn shown_by<'a>(scene: &'a Scene, node: &Id, frame: i32) -> Option<(&'a Id, &'a Block)> {
    let shows = |b: &Block| b.places == *node || scene.holds(&b.places, node);
    let all = scene.layers.iter().flat_map(|(id, l)| l.blocks.iter().filter_map(move |b| Some((id, &**scene.blocks.get(b)?))));
    all.filter(|(_, b)| shows(b)).min_by_key(|(l, b)| (b.local_frame(scene.frame_on(l, frame)).is_none(), b.start))
}

/// How to select a node. One in a drawing also needs the layer.
fn target_of(scene: &Scene, node: &Id, frame: i32) -> Target {
    let layer = shown_by(scene, node, frame).filter(|(_, b)| b.places != *node).map(|s| s.0.clone());
    Target { id: node.clone(), layer }
}

/// The numbers of a node: every setting, and of its points the animated ones.
fn functions<'a>(look: Look<'a>, target: &Target) -> Vec<Function<'a>> {
    let scene = look.scene;
    // A layer stands for the effect on it, also on frames without a block.
    let shown = scene.active_block(&target.id, look.frame).map(|a| &a.block.places).or(scene.placed_on(&target.id).first().copied());
    let Some((id, node)) = scene.nodes.get_key_value(shown.unwrap_or(&target.id)) else { return vec![] };
    let shown = shown_by(scene, id, look.frame);
    let (block, origin) = (shown.map(|s| s.1), shown.map_or(0, |s| scene.origin(s.0, look.frame)));
    // On frames without it, its settings still have names.
    let effect = target.effect(scene, look.frame).unwrap_or(studio_model::Effect { id, node, frame: 0, looped: None, cel: None, layer: None, now: look.frame });
    let all = look.registry.numbers(&effect).into_iter().filter(|(name, label, _)| label.is_some() || node.keys.contains_key(name));
    let one = |(i, (name, label, value)): (usize, (String, Option<&'static str>, f32))| Function {
        node: id,
        label: label.map_or(name.clone(), String::from),
        keys: node.keys.get(&name).map_or(&[], |k| &k[..]),
        block,
        origin,
        color: COLORS[i % COLORS.len()],
        value,
        wired: scene.wires.values().any(|w| w.to == *id && w.socket == name && !w.is_image()),
        name,
    };
    all.enumerate().map(one).filter(|f| f.keys.iter().all(|k| k.list.is_empty())).collect()
}

/// A round step that is at least `size` points.
fn spacing(zoom: f32, size: f32) -> f32 {
    let least = size / zoom;
    let power = 10f32.powf(least.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|n| n * power).find(|n| *n >= least).unwrap_or(least)
}

fn short(value: f32) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

impl Functions {
    /// Whether plain keys are for this panel.
    pub fn has_keys(&self) -> bool {
        self.hovered || !matches!(self.mode, Mode::Nothing)
    }
    /// Call when the panel isn't shown.
    pub fn hide(&mut self) {
        (self.hovered, self.mode, self.typing) = (false, Mode::Nothing, None);
    }

    fn to_screen(&self, at: [f32; 2]) -> Pos2 {
        let c = self.rect.center();
        pos2(c.x + (at[0] - self.center[0]) * self.zoom.x, c.y - (at[1] - self.center[1]) * self.zoom.y)
    }
    fn to_graph(&self, p: Pos2) -> [f32; 2] {
        let c = self.rect.center();
        [(p.x - c.x) / self.zoom.x + self.center[0], (c.y - p.y) / self.zoom.y + self.center[1]]
    }

    fn shows(&self, f: &Function, node: Option<&Id>) -> bool {
        !f.keys.is_empty() && if Some(f.node) == node { !self.hidden.contains(&f.id()) } else { self.pinned.contains(&f.id()) }
    }

    pub fn ui(&mut self, ui: &mut Ui, look: Look) -> Vec<Action> {
        let mut actions = vec![];
        let scene = look.scene;
        let selected = look.node.map(|t| functions(look, t)).unwrap_or_default();
        let node = selected.first().map(|f| f.node);
        if self.node.as_ref() != node {
            self.node = node.cloned();
            (self.fit, self.active, self.typing) = (Some(Fit::All), None, None);
            self.points.clear();
        }
        // Everything else that moves.
        let mut nodes: Vec<&Id> = scene.nodes.iter().filter(|(id, n)| Some(*id) != node && n.keys.values().flatten().any(|k| k.list.is_empty())).map(|n| n.0).collect();
        nodes.sort_by_key(|id| (scene.nodes[*id].name.clone(), scene.nodes[*id].kind.clone()));
        let others: Vec<Vec<Function>> = nodes.iter().map(|id| functions(look, &target_of(scene, id, look.frame)).into_iter().filter(|f| !f.keys.is_empty()).collect()).collect();
        let known = |id: &(Id, String)| selected.iter().chain(others.iter().flatten()).any(|f| f.is(id));
        if self.active.as_ref().is_none_or(|a| !known(a)) {
            let first = selected.iter().find(|f| !f.keys.is_empty()).or(selected.first());
            self.active = first.map(Function::id);
        }
        self.points.retain(|(node, name, frame)| scene.nodes.get(node).and_then(|n| n.keys.get(name)).is_some_and(|k| k.iter().any(|k| k.frame == *frame)));
        let shown: Vec<&Function> = selected.iter().chain(others.iter().flatten()).filter(|f| self.shows(f, node)).collect();
        let active = selected.iter().chain(others.iter().flatten()).find(|f| self.active.as_ref().is_some_and(|a| f.is(a)));

        self.bar(ui, look, active, &mut actions);
        self.formula(ui, look, active, &mut actions);
        let room = ui.available_rect_before_wrap();
        if !room.is_positive() {
            return actions;
        }
        let split = room.left() + LIST.min(room.width() * 0.45);
        let list = Rect::from_min_max(room.min, pos2(split, room.bottom()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| self.list(ui, look, &selected, &others, &mut actions));
        ui.painter().vline(split, room.y_range(), Stroke::new(1.0, theme::LINE));
        self.graph(ui, look, Rect::from_min_max(pos2(split + 1.0, room.top()), room.max), &shown, active, &mut actions);
        actions
    }

    /// The keys that the buttons are for: the selected ones, or else the one that
    /// counts now.
    fn chosen(&self, look: Look, active: Option<&Function>) -> Vec<Point> {
        if !self.points.is_empty() {
            return self.points.iter().cloned().collect();
        }
        active.and_then(|f| Some(f.point(&f.keys[f.governing(look.frame)?]))).into_iter().collect()
    }

    /// Types of keyframes, and the numbers of the selected one.
    fn bar(&mut self, ui: &mut Ui, look: Look, active: Option<&Function>, actions: &mut Vec<Action>) {
        let scene = look.scene;
        let chosen = self.chosen(look, active);
        let key = |(node, name, frame): &Point| scene.nodes.get(node)?.keys.get(name)?.iter().find(|k| k.frame == *frame);
        let keys: Vec<&Keyframe> = chosen.iter().filter_map(key).collect();
        let text = |e: cmd::Refused| e.to_string();
        theme::bar().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            egui::ScrollArea::horizontal().id_salt("function bar").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| ui.horizontal(|ui| {
                ui.set_min_height(24.0);
                ui.spacing_mut().item_spacing.x = 3.0;
                for ease in Ease::ALL {
                    let on = !keys.is_empty() && keys.iter().all(|k| k.ease == ease);
                    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 24.0), Sense::click());
                    let (name, hint) = ease_name(ease);
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
                    let color = theme::paint_button(ui, rect, &response, on);
                    paint_key(ui.painter(), rect.center(), 5.5, ease, color, Stroke::NONE);
                    if response.on_hover_text(format!("{name}\n{hint}")).clicked() {
                        match active {
                            _ if !chosen.is_empty() => actions.push(Action::Change(cmd::set_point_ease(scene, &chosen, ease).map_err(text))),
                            Some(f) if ease == Ease::Expression && !f.wired => {
                                actions.push(Action::Change(cmd::set_expression(scene, &(f.node.clone(), f.name.clone(), 0), f.value, "value").map_err(text)));
                            }
                            Some(_) => actions.push(Action::Say("Add a keyframe first, with the button beside the name".into())),
                            None => actions.push(Action::Say("Select a node with settings first".into())),
                        }
                    }
                }
                let curve = !keys.is_empty() && keys.iter().all(|k| k.ease == Ease::Curve);
                let corner = curve && keys.iter().all(|k| k.corner);
                let button = ui.add_enabled(curve, egui::Button::new(if corner { "Corner" } else { "Straight" }).min_size(vec2(62.0, 0.0)));
                let hint = "Whether both handles of a curve stay in one line, or each has its own direction. Holding Ctrl while dragging a handle also makes a corner";
                if button.on_hover_text(hint).on_disabled_hover_text(hint).clicked() {
                    actions.push(Action::Change(cmd::set_corner(scene, &chosen, !corner).map_err(text)));
                }
                theme::divider(ui);
                ui.spacing_mut().item_spacing.x = 6.0;
                if let ([point], [key]) = (&chosen[..], &keys[..]) {
                    let start = shown_by(scene, &point.0, look.frame).map_or(0, |s| s.1.start + scene.origin(s.0, look.frame));
                    let (mut frame, mut value) = (start + key.frame + 1, key.value);
                    ui.weak("Frame");
                    let field = ui.add(egui::DragValue::new(&mut frame).speed(0.1).update_while_editing(false));
                    if frame != start + key.frame + 1 {
                        let by = frame - 1 - start - key.frame;
                        let change = cmd::move_points(scene, &chosen, by, 0.0).map_err(text);
                        self.points = [(point.0.clone(), point.1.clone(), key.frame + by)].into();
                        actions.push(Action::Change(self.stepped(&field, change)));
                    }
                    ui.weak("Value");
                    let field = ui.add(egui::DragValue::new(&mut value).speed(1.0 / self.zoom.y.max(1e-6)).max_decimals(3).update_while_editing(false));
                    if value != key.value {
                        let change = cmd::set_point(scene, point, value).map_err(text);
                        actions.push(Action::Change(self.stepped(&field, change)));
                    }
                } else if chosen.len() > 1 {
                    ui.weak(format!("{} keyframes", chosen.len()));
                } else {
                    ui.weak("No keyframe");
                }
                theme::divider(ui);
                if ui.button("Fit").on_hover_text("Show all curves (Home), or what is selected (.)").clicked() {
                    self.fit = Some(Fit::All);
                }
            }));
        });
    }

    /// Everything until a number is let go is one step.
    fn stepped(&mut self, field: &egui::Response, change: Result<Transaction, String>) -> Result<Transaction, String> {
        if field.drag_started() || self.step.is_none() {
            self.step = Some(Id::new("step"));
        }
        let step = self.step.clone().filter(|_| field.dragged());
        change.map(|t| if let Some(step) = step { t.merged(&step) } else { t })
    }

    /// The formula that counts now, if there is one.
    fn formula(&mut self, ui: &mut Ui, look: Look, active: Option<&Function>, actions: &mut Vec<Action>) {
        let chosen = self.chosen(look, active);
        let point = match &self.typing {
            Some((point, ..)) => Some(point.clone()),
            None => chosen.first().filter(|_| chosen.len() == 1).cloned(),
        };
        let key = point.as_ref().and_then(|(node, name, frame)| look.scene.nodes.get(node)?.keys.get(name)?.iter().find(|k| k.frame == *frame));
        let Some((point, key)) = point.zip(key).filter(|(_, k)| k.ease == Ease::Expression) else {
            self.typing = None;
            return;
        };
        let saved = key.expression.as_ref().map_or("value", |e| e.text()).to_string();
        let mut set = None;
        egui::Frame::NONE.fill(theme::PANEL).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("fx").font(theme::bold(13.0)).color(KEYED)).on_hover_text("The value follows this formula until the next keyframe");
                let mut text = self.typing.as_ref().map_or(saved.clone(), |t| t.1.clone());
                let room = (ui.available_width() - 130.0).max(80.0);
                let edit = ui.add(egui::TextEdit::singleline(&mut text).id_salt("formula").font(egui::TextStyle::Monospace).desired_width(room));
                if edit.has_focus() {
                    let step = self.typing.take().map_or_else(|| Id::new("step"), |t| t.2);
                    if edit.changed() {
                        set = Some((text.clone(), Some(step.clone())));
                    }
                    self.typing = Some((point.clone(), text, step));
                } else {
                    self.typing = None;
                }
                ui.menu_button("Examples", |ui| {
                    ui.set_min_width(300.0);
                    for (name, example) in EXAMPLES {
                        if ui.add(egui::Button::new(*name).shortcut_text(*example)).clicked() {
                            set = Some((example.to_string(), None));
                            self.typing = None;
                            ui.close();
                        }
                    }
                });
                ui.menu_button("?", |ui| {
                    ui.set_max_width(520.0);
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        egui::Grid::new("formula help").num_columns(2).spacing([18.0, 4.0]).show(ui, |ui| {
                            for (name, what) in NAMES.iter().chain(FUNCTIONS) {
                                ui.add(egui::Label::new(egui::RichText::new(*name).monospace().color(theme::STRONG)).wrap());
                                ui.add(egui::Label::new(*what).wrap());
                                ui.end_row();
                            }
                        });
                    });
                })
                .response
                .on_hover_text("What a formula can use");
            });
            let typed = self.typing.as_ref().map(|t| Expression::new(&t.1));
            let problem = match typed.as_ref().or(key.expression.as_ref()) {
                Some(e) => e.problem().map(String::from),
                None => None,
            };
            if let Some(problem) = problem {
                ui.colored_label(ui.visuals().warn_fg_color, problem);
            }
        });
        if let Some((text, step)) = set {
            let change = cmd::set_expression(look.scene, &point, key.value, &text).map_err(|e| e.to_string());
            actions.push(Action::Change(change.map(|t| if let Some(step) = step { t.merged(&step) } else { t })));
        }
    }

    fn list(&mut self, ui: &mut Ui, look: Look, selected: &[Function], others: &[Vec<Function>], actions: &mut Vec<Action>) {
        egui::ScrollArea::vertical().id_salt("function list").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(4.0);
            let name = |id: &Id| {
                let node = label(look.registry, &look.scene.nodes[id]);
                let layer = shown_by(look.scene, id, look.frame).map(|(l, _)| look.scene.layers[l].name.clone());
                layer.map_or(node.clone(), |l| if l.eq_ignore_ascii_case(&node) { l } else { format!("{l} / {node}") })
            };
            match selected.first() {
                Some(first) => {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.add(egui::Label::new(egui::RichText::new(name(first.node)).font(theme::bold(12.0)).color(theme::STRONG)).truncate());
                    });
                    ui.add_space(2.0);
                    for f in selected {
                        self.row(ui, look, f, true, actions);
                    }
                }
                None => {
                    egui::Frame::NONE.inner_margin(10).show(ui, |ui| ui.weak(if look.node.is_some() { "This node has no numbers to animate." } else { "Select a node to see its curves." }));
                }
            }
            if others.is_empty() {
                return;
            }
            ui.add_space(8.0);
            let heading = ui.horizontal(|ui| {
                ui.add_space(6.0);
                let sign = if self.others { "- " } else { "+ " };
                ui.add(egui::Button::new(egui::RichText::new(format!("{sign}Other animated nodes ({})", others.len())).color(theme::WEAK)).frame(false))
            });
            if heading.inner.on_hover_text("Show their curves behind these, or select them").clicked() {
                self.others = !self.others;
            }
            let open = self.others;
            for all in others.iter().filter(|_| open) {
                let Some(first) = all.first() else { continue };
                let title = ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.add(egui::Label::new(egui::RichText::new(name(first.node)).color(theme::TEXT)).truncate().sense(Sense::click()))
                });
                if title.inner.on_hover_text("Click to select this node").clicked() {
                    actions.push(Action::Select(target_of(look.scene, first.node, look.frame)));
                }
                for f in all {
                    self.row(ui, look, f, false, actions);
                }
            }
            ui.add_space(8.0);
        });
    }

    /// The name of a function, with its value and its keyframe on this frame.
    fn row(&mut self, ui: &mut Ui, look: Look, f: &Function, own: bool, actions: &mut Vec<Action>) {
        let scene = look.scene;
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let (id, painter) = (f.id(), ui.painter_at(rect));
        let salt = ui.scope_id().with(("function", f.node.as_str(), &f.name));
        let is_active = self.active.as_ref() == Some(&id);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, is_active, &f.label));
        if is_active {
            painter.rect_filled(rect, 0.0, theme::RAISED);
            painter.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, theme::ACCENT);
        } else if response.hovered() {
            painter.rect_filled(rect, 0.0, theme::BAR);
        }
        let animated = !f.keys.is_empty();
        let on = animated && if own { !self.hidden.contains(&id) } else { self.pinned.contains(&id) };
        let dot = pos2(rect.left() + 16.0, rect.center().y);
        let eye = ui.interact(Rect::from_center_size(dot, vec2(20.0, ROW)), salt.with("dot"), if animated { Sense::click() } else { Sense::hover() });
        let color = if animated { f.color } else { theme::EDGE };
        painter.circle(dot, 4.5, if on { color } else { Color32::TRANSPARENT }, Stroke::new(1.5, color));
        if animated && eye.on_hover_text("Show or hide this curve").clicked() {
            let set = if own { &mut self.hidden } else { &mut self.pinned };
            if !set.remove(&id) {
                set.insert(id.clone());
            }
        }
        let text = if f.wired || !animated { theme::WEAK } else if is_active { theme::STRONG } else { theme::TEXT };
        let mut job = egui::text::LayoutJob::simple_singleline(f.label.clone(), FontId::proportional(12.0), text);
        let right = rect.right() - 92.0;
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - rect.left() - 32.0).max(1.0));
        let galley = painter.layout_job(job);
        painter.galley(pos2(rect.left() + 28.0, rect.center().y - galley.size().y / 2.0), galley, text);
        if f.wired {
            painter.text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, "from the graph", FontId::proportional(10.5), theme::WEAK);
        } else if let Some(effect) = target_of(scene, f.node, look.frame).effect(scene, look.frame) {
            let state = state(&effect, &f.name);
            let spot = Rect::from_center_size(pos2(rect.right() - 82.0, rect.center().y), vec2(16.0, ROW));
            let key = ui.interact(spot, salt.with("key"), Sense::click());
            paint_state(&painter, spot.center(), 4.5, state, key.hovered());
            let change = key_clicks(&key, scene, &effect, &f.name, Now::Number(f.value));
            actions.extend(change.map(|t| Action::Change(t.map_err(|e| e.to_string()))));
            key.on_hover_text(state_hint(state));
            let mut value = f.value;
            let place = Rect::from_min_max(pos2(rect.right() - 70.0, rect.top() + 2.0), pos2(rect.right() - 6.0, rect.bottom() - 2.0));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt(salt.with("value")));
            inner.spacing_mut().interact_size.y = place.height();
            inner.spacing_mut().button_padding.y = 0.0;
            if state != State::Still {
                inner.style_mut().visuals.override_text_color = Some(if state.is_key() { KEYED } else { MOVING });
            }
            let formula = f.governing(look.frame).is_some_and(|i| f.keys[i].ease == Ease::Expression);
            if formula {
                inner.add_sized(place.size(), egui::Label::new(short(value))).on_hover_text("A formula sets this. Click the name to see it");
            } else {
                let field = inner.add_sized(place.size(), egui::DragValue::new(&mut value).speed((f.value.abs() / 100.0).clamp(0.01, 1.0)).max_decimals(3).update_while_editing(false));
                if value != f.value {
                    let change = cmd::set_values(scene, f.node, &[(&f.name, value)], Some(effect.frame)).map_err(|e| e.to_string());
                    actions.push(Action::Change(self.stepped(&field, change)));
                }
            }
        }
        if response.double_clicked() && own {
            // Only this one, or all of them again.
            let rest = |id: &(Id, String)| id.0 == *f.node && id.1 != f.name;
            if self.hidden.iter().any(rest) {
                self.hidden.retain(|id| id.0 != *f.node);
            } else {
                self.hidden.extend(scene.nodes[f.node].keys.keys().filter(|k| **k != f.name).map(|k| (f.node.clone(), k.clone())));
            }
            self.fit = Some(Fit::All);
        } else if response.clicked() {
            self.points.retain(|p| p.0 == *f.node && p.1 == f.name);
            self.active = Some(id.clone());
            if own {
                self.hidden.remove(&id);
            } else {
                self.pinned.insert(id);
            }
        }
        if own && animated {
            response.on_hover_text("Double-click to show only this curve, or all of them again");
        }
    }

    fn show_fitted(&mut self, look: Look, shown: &[&Function]) {
        let Some(fit) = self.fit.take() else { return };
        let mut frames: Vec<f32> = vec![];
        let mut values: Vec<f32> = vec![];
        for f in shown {
            for key in f.keys.iter().filter(|k| fit == Fit::All || self.points.contains(&f.point(k))) {
                let at = (f.start() + key.frame) as f32;
                frames.push(at);
                values.push(f.at(look.scene, at));
            }
        }
        let formula = shown.iter().any(|f| f.keys.iter().any(|k| k.ease == Ease::Expression));
        if fit == Fit::All && (formula || frames.len() < 2) {
            frames.extend([0.0, (look.scene.info.length - 1) as f32]);
        }
        let range = |all: &[f32]| all.iter().copied().fold(None, |r: Option<(f32, f32)>, n| Some(r.map_or((n, n), |(a, b)| (a.min(n), b.max(n)))));
        let Some((first, last)) = range(&frames) else { return };
        // Curves can go past their keys.
        for f in shown.iter().filter(|_| fit == Fit::All) {
            values.extend((0..=200).map(|i| f.at(look.scene, first + (last - first) * i as f32 / 200.0)));
        }
        let (low, high) = range(&values).unwrap_or((0.0, 1.0));
        let room = (self.rect.size() - vec2(90.0, 60.0)).max(Vec2::splat(20.0));
        let tall = if high - low > 1e-6 { high - low } else { (high.abs() * 0.2).max(1.0) };
        self.zoom = vec2((room.x / (last - first).max(4.0)).clamp(*ACROSS.start(), *ACROSS.end()), (room.y / tall).clamp(*UP.start(), *UP.end()));
        self.center = [(first + last) / 2.0, (low + high) / 2.0];
    }

    /// The places of a key's handles, if they matter.
    fn handles_of(f: &Function, i: usize) -> [Option<[f32; 2]>; 2] {
        let key = &f.keys[i];
        let shapes = |ease: Ease| !matches!(ease, Ease::Hold | Ease::Expression);
        let [left, right] = handles(f.keys, i);
        let at = |h: [f32; 2]| [(f.start() + key.frame) as f32 + h[0], key.value + h[1]];
        [(i > 0 && shapes(f.keys[i - 1].ease)).then(|| at(left)), (i + 1 < f.keys.len() && shapes(key.ease)).then(|| at(right))]
    }

    fn hit(&self, look: Look, shown: &[&Function], p: Pos2) -> Option<Hit> {
        let mut near: Option<(f32, Hit)> = None;
        let mut check = |at: [f32; 2], less: f32, hit| {
            let d = self.to_screen(at).distance(p) + less;
            if d < REACH && near.is_none_or(|n| d < n.0) {
                near = Some((d, hit));
            }
        };
        for (n, f) in shown.iter().enumerate() {
            let front = if self.active.as_ref().is_some_and(|a| f.is(a)) { 0.0 } else { 2.0 };
            for (i, key) in f.keys.iter().enumerate() {
                let at = (f.start() + key.frame) as f32;
                check([at, f.at(look.scene, at)], front, Hit::Key(n, i));
                if self.points.contains(&f.point(key)) {
                    for (at, side) in Self::handles_of(f, i).into_iter().zip([Side::Left, Side::Right]) {
                        if let Some(at) = at {
                            check(at, front, Hit::Handle(n, i, side));
                        }
                    }
                }
            }
        }
        let curve = || {
            let away = |f: &Function| (self.to_screen([0.0, f.at(look.scene, self.to_graph(p)[0])]).y - p.y).abs();
            let all = shown.iter().enumerate().map(|(n, f)| (away(f), n)).filter(|(d, _)| *d < REACH);
            all.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, n)| Hit::Curve(n))
        };
        near.map(|n| n.1).or_else(curve)
    }

    #[expect(clippy::too_many_arguments)]
    fn graph(&mut self, ui: &mut Ui, look: Look, whole: Rect, shown: &[&Function], active: Option<&Function>, actions: &mut Vec<Action>) {
        let ruler = Rect::from_min_size(whole.min, vec2(whole.width(), RULER));
        self.rect = Rect::from_min_max(ruler.left_bottom(), whole.max);
        self.hovered = false;
        if !self.rect.is_positive() || self.rect.width() < 20.0 {
            return;
        }
        self.show_fitted(look, shown);
        let response = ui.interact(self.rect, ui.scope_id().with("curves"), Sense::click_and_drag());
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let over = pointer.filter(|p| whole.contains(*p) && ui.rect_contains_pointer(whole));
        self.hovered = over.is_some();
        self.navigate(ui, &response, over);
        let on_ruler = ui.interact(ruler, ui.scope_id().with("curve ruler"), Sense::click_and_drag());
        if let Some(p) = on_ruler.interact_pointer_pos().filter(|_| on_ruler.is_pointer_button_down_on() || on_ruler.clicked()) {
            self.mode = Mode::Scrub;
            actions.push(Action::Seek(self.to_graph(p)[0].round() as i32));
        }
        let hit = over.filter(|p| self.rect.contains(*p)).and_then(|p| self.hit(look, shown, p));
        if self.has_keys() && ui.memory(|m| m.focused().is_none()) {
            self.keys(ui, look, shown, actions);
        }
        self.mouse(ui, look, shown, &response, pointer, hit, actions);
        self.paint(ui, look, ruler, shown, hit);
        if let (Mode::Box { from }, Some(p)) = (&self.mode, pointer) {
            let area = Rect::from_two_pos(*from, p).intersect(self.rect);
            ui.painter().rect(area, 0.0, Color32::from_white_alpha(14), Stroke::new(1.0, Color32::from_white_alpha(140)), StrokeKind::Inside);
        }
        response.context_menu(|ui| self.menu(ui, look, actions));
        if shown.is_empty() {
            let text = match active {
                Some(_) => "Nothing is animated here. Click the diamond beside a name to add a keyframe,\nor the triangle at the top for a formula.",
                None => "Select a node on the timeline, in the graph, or on the left.",
            };
            ui.painter().text(self.rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(12.5), theme::WEAK);
        }
    }

    fn navigate(&mut self, ui: &Ui, response: &egui::Response, over: Option<Pos2>) {
        if response.dragged_by(PointerButton::Middle) || over.is_some() && ui.input(|i| i.pointer.middle_down()) {
            let d = ui.input(|i| i.pointer.delta());
            self.center = [self.center[0] - d.x / self.zoom.x, self.center[1] + d.y / self.zoom.y];
        }
        let Some(p) = over else { return };
        let (scroll, pinch, modifiers) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers));
        // egui turns Ctrl+wheel into a pinch, and Shift+wheel goes sideways.
        let by = ((scroll.x + scroll.y) / 300.0).exp() * pinch;
        if by == 1.0 {
            return;
        }
        let before = self.to_graph(p);
        let (x, y) = (if modifiers.command { 1.0 } else { by }, if modifiers.shift { 1.0 } else { by });
        self.zoom = vec2((self.zoom.x * x).clamp(*ACROSS.start(), *ACROSS.end()), (self.zoom.y * y).clamp(*UP.start(), *UP.end()));
        let after = self.to_graph(p);
        self.center = [0, 1].map(|k| self.center[k] + before[k] - after[k]);
    }

    fn keys(&mut self, ui: &Ui, look: Look, shown: &[&Function], actions: &mut Vec<Action>) {
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if !matches!(self.mode, Mode::Nothing) {
            if pressed(Key::Escape) {
                self.cancel(actions);
            }
            return;
        }
        if pressed(Key::X) | pressed(Key::Delete) | pressed(Key::Backspace) {
            self.delete(look, actions);
        }
        if pressed(Key::Home) {
            self.fit = Some(Fit::All);
        }
        if pressed(Key::Period) {
            self.fit = Some(if self.points.is_empty() { Fit::All } else { Fit::Selected });
        }
        if pressed(Key::A) {
            self.points = shown.iter().flat_map(|f| f.keys.iter().map(|k| f.point(k))).collect();
        }
    }

    fn delete(&mut self, look: Look, actions: &mut Vec<Action>) {
        if self.points.is_empty() {
            return actions.push(Action::Say("Select keyframes to delete first".into()));
        }
        let points: Vec<Point> = std::mem::take(&mut self.points).into_iter().collect();
        actions.push(Action::Change(cmd::remove_points(look.scene, &points).map_err(|e| e.to_string())));
    }

    /// Puts everything back to where the drag started.
    fn cancel(&mut self, actions: &mut Vec<Action>) {
        match std::mem::replace(&mut self.mode, Mode::Nothing) {
            Mode::Keys { scene, points, step, .. } => {
                actions.push(Action::Change(cmd::move_points(&scene, &points, 0, 0.0).map(|t| t.merged(&step)).map_err(|e| e.to_string())));
                self.points = points.into_iter().collect();
            }
            Mode::Handle { scene, point, step, .. } => {
                actions.push(Action::Change(cmd::move_points(&scene, &[point], 0, 0.0).map(|t| t.merged(&step)).map_err(|e| e.to_string())));
            }
            _ => {}
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn mouse(&mut self, ui: &Ui, look: Look, shown: &[&Function], response: &egui::Response, pointer: Option<Pos2>, hit: Option<Hit>, actions: &mut Vec<Action>) {
        let (down, origin, modifiers) = ui.input(|i| (i.pointer.primary_down(), i.pointer.press_origin(), i.modifiers));
        let Some(pointer) = pointer else { return };
        let at = self.to_graph(pointer);
        let moved = ui.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_released());
        match &self.mode {
            Mode::Nothing => {}
            _ if ui.input(|i| i.pointer.secondary_pressed()) => return self.cancel(actions),
            Mode::Scrub => {
                if !down {
                    self.mode = Mode::Nothing;
                }
                return;
            }
            Mode::Keys { scene, points, from, step } => {
                let (mut by, mut more) = ((at[0] - from[0]).round() as i32, at[1] - from[1]);
                if modifiers.shift {
                    // Along the direction that it went further in.
                    let far = [(at[0] - from[0]).abs() * self.zoom.x, more.abs() * self.zoom.y];
                    if far[0] > far[1] { more = 0.0 } else { by = 0 }
                }
                // Nothing goes to before the scene.
                let start = |p: &Point| shown_by(scene, &p.0, look.frame).map_or(0, |s| s.1.start + scene.origin(s.0, look.frame));
                by = by.max(points.iter().map(|p| -start(p) - p.2).max().unwrap_or(by));
                if modifiers.command && points.len() == 1 {
                    // To whole numbers.
                    let value = scene.nodes[&points[0].0].keys[&points[0].1].iter().find(|k| k.frame == points[0].2).map_or(0.0, |k| k.value);
                    more = (value + more).round() - value;
                }
                if moved {
                    let change = cmd::move_points(scene, points, by, more).map(|t| t.merged(step));
                    actions.push(Action::Change(change.map_err(|e| e.to_string())));
                    self.points = points.iter().map(|p| (p.0.clone(), p.1.clone(), p.2 + by)).collect();
                }
                ui.set_cursor_icon(CursorIcon::Grabbing);
                if !down {
                    self.mode = Mode::Nothing;
                }
                return;
            }
            Mode::Handle { scene, point, side, step } => {
                let key = scene.nodes.get(&point.0).and_then(|n| n.keys.get(&point.1)?.iter().find(|k| k.frame == point.2));
                let start = shown_by(scene, &point.0, look.frame).map_or(0, |s| s.1.start + scene.origin(s.0, look.frame));
                if let Some(key) = key.filter(|_| moved) {
                    let to = [at[0] - (start + key.frame) as f32, at[1] - key.value];
                    let change = cmd::set_handle(scene, point, *side, to, modifiers.command).map(|t| t.merged(step));
                    actions.push(Action::Change(change.map_err(|e| e.to_string())));
                }
                ui.set_cursor_icon(CursorIcon::Grabbing);
                if !down {
                    self.mode = Mode::Nothing;
                }
                return;
            }
            Mode::Box { from } => {
                if down {
                    return;
                }
                let area = Rect::from_two_pos(*from, pointer);
                if !modifiers.shift {
                    self.points.clear();
                }
                for f in shown {
                    let inside = f.keys.iter().filter(|k| {
                        let frame = (f.start() + k.frame) as f32;
                        area.contains(self.to_screen([frame, f.at(look.scene, frame)]))
                    });
                    let found: Vec<Point> = inside.map(|k| f.point(k)).collect();
                    self.points.extend(found);
                }
                self.mode = Mode::Nothing;
                return;
            }
        }

        if hit.is_some() && response.hovered() {
            ui.set_cursor_icon(if matches!(hit, Some(Hit::Curve(_))) { CursorIcon::PointingHand } else { CursorIcon::Grab });
        }
        if response.drag_started_by(PointerButton::Primary) {
            let origin = origin.unwrap_or(pointer);
            let step = Id::new("step");
            match self.hit(look, shown, origin) {
                Some(Hit::Handle(n, i, side)) => {
                    self.mode = Mode::Handle { scene: look.scene.clone(), point: shown[n].point(&shown[n].keys[i]), side, step };
                }
                Some(Hit::Key(n, i)) => {
                    let point = shown[n].point(&shown[n].keys[i]);
                    self.active = Some(shown[n].id());
                    if !self.points.contains(&point) {
                        if !modifiers.shift {
                            self.points.clear();
                        }
                        self.points.insert(point);
                    }
                    self.mode = Mode::Keys { scene: look.scene.clone(), points: self.points.iter().cloned().collect(), from: self.to_graph(origin), step };
                }
                _ => self.mode = Mode::Box { from: origin },
            }
            return;
        }
        if response.double_clicked()
            && let Some(Hit::Curve(n)) = hit
        {
            // A keyframe that doesn't change the curve.
            let (f, frame) = (shown[n], at[0].round() as i32);
            let local = frame - f.start();
            let local = f.block.and_then(Block::repeats).map_or(local, |length| local.rem_euclid(length));
            let change = cmd::add_keys(look.scene, f.node, &[(&f.name, f.at(look.scene, frame as f32))], local);
            self.points = [(f.node.clone(), f.name.clone(), local)].into();
            actions.push(Action::Change(change.map_err(|e| e.to_string())));
        } else if response.clicked() || response.secondary_clicked() {
            match hit {
                Some(Hit::Key(n, i)) => {
                    let point = shown[n].point(&shown[n].keys[i]);
                    self.active = Some(shown[n].id());
                    let there = self.points.contains(&point);
                    if modifiers.shift && there && response.clicked() {
                        self.points.remove(&point);
                    } else if !there || response.clicked() {
                        if !modifiers.shift {
                            self.points.clear();
                        }
                        self.points.insert(point);
                    }
                }
                Some(Hit::Curve(n)) => {
                    self.active = Some(shown[n].id());
                    self.points.clear();
                }
                Some(Hit::Handle(..)) => {}
                None if response.clicked() => self.points.clear(),
                None => {}
            }
        }
    }

    fn menu(&mut self, ui: &mut Ui, look: Look, actions: &mut Vec<Action>) {
        ui.set_min_width(190.0);
        let points: Vec<Point> = self.points.iter().cloned().collect();
        let entry = |ui: &mut Ui, enabled: bool, name: &str, keys: &str| {
            let clicked = ui.add_enabled(enabled, egui::Button::new(name).shortcut_text(keys)).clicked();
            if clicked {
                ui.close();
            }
            clicked
        };
        if !points.is_empty() {
            let eases: BTreeSet<Ease> = points.iter().filter_map(|(node, name, frame)| Some(look.scene.nodes.get(node)?.keys.get(name)?.iter().find(|k| k.frame == *frame)?.ease)).collect();
            if let Some(ease) = ease_menu(ui, eases.first().copied().filter(|_| eases.len() == 1), &Ease::ALL) {
                actions.push(Action::Change(cmd::set_point_ease(look.scene, &points, ease).map_err(|e| e.to_string())));
            }
            ui.separator();
            for (name, corner) in [("Handles in one line", false), ("Handles with a corner", true)] {
                if entry(ui, true, name, "") {
                    actions.push(Action::Change(cmd::set_corner(look.scene, &points, corner).map_err(|e| e.to_string())));
                }
            }
            ui.separator();
            if entry(ui, true, "Delete", "X") {
                self.delete(look, actions);
            }
        }
        if entry(ui, true, "Show all curves", "Home") {
            self.fit = Some(Fit::All);
        }
        if entry(ui, !points.is_empty(), "Show what is selected", ".") {
            self.fit = Some(Fit::Selected);
        }
        ui.separator();
        ui.weak("Double-click a curve to add a keyframe.\nWheel zooms, Ctrl only the values, Shift\nonly the frames. Middle drag moves.");
    }

    fn paint(&self, ui: &Ui, look: Look, ruler: Rect, shown: &[&Function], hit: Option<Hit>) {
        let painter = ui.painter_at(self.rect);
        painter.rect_filled(self.rect, 0.0, theme::BACK);
        let length = look.scene.info.length;
        // The frames outside the scene are darker.
        let ends = [self.to_screen([0.0; 2]).x, self.to_screen([(length - 1) as f32, 0.0]).x];
        for outside in [Rect::from_x_y_ranges(self.rect.left()..=ends[0], self.rect.y_range()), Rect::from_x_y_ranges(ends[1]..=self.rect.right(), self.rect.y_range())] {
            if outside.is_positive() {
                painter.rect_filled(outside, 0.0, theme::DEEP);
            }
        }
        let numbers = ui.painter_at(ruler);
        numbers.rect_filled(ruler, 0.0, theme::BAR);
        let line = |strong: bool| Stroke::new(1.0, Color32::from_white_alpha(if strong { 34 } else { 12 }));
        let step = spacing(self.zoom.x, 42.0).max(1.0).round() as i32;
        let (first, last) = (self.to_graph(self.rect.min)[0].floor() as i32, self.to_graph(self.rect.max)[0].ceil() as i32);
        // People count from 1, and expect round numbers.
        let mut frame = (first + 1).div_euclid(step) * step - 1;
        while frame <= last {
            let x = self.to_screen([frame as f32, 0.0]).x;
            painter.vline(x, self.rect.y_range(), line(false));
            if (0..length).contains(&frame) && frame != look.frame {
                numbers.text(pos2(x, ruler.center().y), Align2::CENTER_CENTER, frame + 1, FontId::proportional(10.5), theme::WEAK);
            }
            frame += step;
        }
        let step = spacing(self.zoom.y, 30.0);
        let (low, high) = (self.to_graph(self.rect.max)[1], self.to_graph(self.rect.min)[1]);
        let mut labels = vec![];
        for i in (low / step).floor() as i64..=(high / step).ceil() as i64 {
            let value = i as f32 * step;
            let y = self.to_screen([0.0, value]).y;
            painter.hline(self.rect.x_range(), y, line(i == 0));
            labels.push((pos2(self.rect.left() + 5.0, y - 1.0), short(value)));
        }
        let front = |f: &Function| self.active.as_ref().is_some_and(|a| f.is(a));
        let mut order: Vec<usize> = (0..shown.len()).collect();
        order.sort_by_key(|n| front(shown[*n]));
        for n in order {
            self.paint_function(&painter, look, shown[n], front(shown[n]), hit.and_then(|h| match h {
                Hit::Key(m, i) if m == n => Some(i),
                _ => None,
            }));
        }
        for (at, text) in labels {
            painter.text(at + vec2(0.0, 0.0), Align2::LEFT_BOTTOM, text, FontId::proportional(10.0), theme::WEAK);
        }
        let x = self.to_screen([look.frame as f32, 0.0]).x;
        painter.vline(x, self.rect.y_range(), Stroke::new(1.5, theme::PLAYHEAD.gamma_multiply(0.8)));
        let number = numbers.layout_no_wrap((look.frame + 1).to_string(), theme::bold(10.5), theme::ON_ACCENT);
        let flag = Rect::from_center_size(pos2(x, ruler.center().y), number.size() + vec2(8.0, 2.0));
        numbers.rect_filled(flag, 4.0, theme::PLAYHEAD);
        numbers.galley(flag.center() - number.size() / 2.0, number, theme::ON_ACCENT);
        for f in shown.iter().filter(|f| front(f)) {
            painter.circle(self.to_screen([look.frame as f32, f.at(look.scene, look.frame as f32)]), 3.0, theme::PLAYHEAD, Stroke::NONE);
        }
    }

    fn paint_function(&self, painter: &Painter, look: Look, f: &Function, front: bool, over: Option<usize>) {
        let color = if front { f.color } else { f.color.gamma_multiply(0.45) };
        let width = if front { 2.2 } else { 1.4 };
        // Enough places for any shape, with one on both sides of each jump.
        let mut frames: Vec<f32> = (0..=(self.rect.width() / 2.0) as i32).map(|i| self.to_graph(pos2(self.rect.left() + i as f32 * 2.0, 0.0))[0]).collect();
        let (left, right) = (frames[0], frames[frames.len() - 1]);
        let rounds = f.block.and_then(Block::repeats).map_or(0, |length| ((right - f.start() as f32) / length as f32).clamp(0.0, 500.0) as i32);
        for round in 0..=rounds {
            let from = f.start() + round * f.block.map_or(0, |b| b.content_length);
            frames.extend(f.keys.iter().map(|k| (from + k.frame) as f32).filter(|x| *x >= left && *x <= right).flat_map(|x| [x - 1e-3, x]));
        }
        frames.sort_by(f32::total_cmp);
        let points: Vec<Pos2> = frames.into_iter().map(|x| self.to_screen([x, f.at(look.scene, x)])).collect();
        // Where a value goes on without keyframes, it is only a thin line.
        let ends = [f.keys.first(), f.keys.last()].map(|k| k.map_or(0.0, |k| self.to_screen([(f.start() + k.frame) as f32, 0.0]).x));
        let goes_on = f.keys.last().is_some_and(|k| k.ease == Ease::Expression) || rounds > 0;
        let far = self.rect.height() * 4.0;
        let points: Vec<Pos2> = points.into_iter().map(|p| pos2(p.x, p.y.clamp(self.rect.top() - far, self.rect.bottom() + far))).collect();
        let inside = |p: &Pos2| p.x >= ends[0] - 0.5 && (goes_on || p.x <= ends[1] + 0.5);
        let from = points.iter().position(inside).unwrap_or(points.len());
        let to = points.iter().rposition(inside).map_or(from, |i| i + 1);
        let thin = Stroke::new(1.0, color.gamma_multiply(0.5));
        if from > 0 {
            painter.extend(Shape::dashed_line(&points[..(from + 1).min(points.len())], thin, 4.0, 4.0));
        }
        if to < points.len() {
            painter.extend(Shape::dashed_line(&points[to.saturating_sub(1)..], thin, 4.0, 4.0));
        }
        if to > from {
            painter.line(points[from..to].to_vec(), Stroke::new(width, color));
        }
        for (i, key) in f.keys.iter().enumerate() {
            let frame = (f.start() + key.frame) as f32;
            let at = self.to_screen([frame, f.at(look.scene, frame)]);
            let selected = self.points.contains(&f.point(key));
            if selected {
                for handle in Self::handles_of(f, i).into_iter().flatten().map(|h| self.to_screen(h)) {
                    painter.line_segment([at, handle], Stroke::new(1.2, Color32::from_white_alpha(170)));
                    painter.circle(handle, 3.8, theme::ACCENT, Stroke::new(1.0, Color32::from_black_alpha(200)));
                }
            }
            if !self.rect.expand(10.0).contains(at) {
                continue;
            }
            let size = if over == Some(i) { 6.5 } else { 5.0 };
            let fill = if selected { theme::STRONG } else { color };
            let edge = if selected { Stroke::new(2.0, theme::ACCENT) } else { Stroke::new(1.0, Color32::from_black_alpha(200)) };
            paint_key(painter, at, size, key.ease, fill, edge);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Event;
    use studio_model::{Editor, Node};

    struct Test {
        ctx: egui::Context,
        panel: Functions,
        editor: Editor,
        registry: Registry,
        node: Id,
        frame: i32,
        said: Option<String>,
        time: f64,
    }

    impl Test {
        /// A node that moves to the right.
        fn new() -> Test {
            let mut editor = Editor::new(Scene::new("Shot", 48));
            let (t, node) = cmd::add_graph_node(editor.scene(), &Id::root(), Node::new("core.transform"), [0.0; 2]).unwrap();
            editor.apply(t).unwrap();
            for (frame, x) in [(0, 0.0), (20, 100.0), (40, 100.0)] {
                editor.apply(cmd::add_keys(editor.scene(), &node, &[("x", x)], frame).unwrap()).unwrap();
            }
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut t = Test { ctx, panel: Functions::default(), editor, registry: Registry::builtin(), node, frame: 0, said: None, time: 0.0 };
            t.redraw(vec![], Modifiers::NONE);
            t.redraw(vec![], Modifiers::NONE);
            t
        }
        fn redraw(&mut self, events: Vec<Event>, modifiers: Modifiers) {
            self.time += 0.5;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 500.0)));
            let events = std::iter::once(Event::ModifiersChanged(modifiers)).chain(events).collect();
            let input = egui::RawInput { screen_rect, events, time: Some(self.time), ..Default::default() };
            let scene = self.editor.scene().clone();
            let target = Target { id: self.node.clone(), layer: None };
            let mut actions = vec![];
            let mut output = self.ctx.clone().run_ui(input, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    actions.extend(self.panel.ui(ui, Look { scene: &scene, registry: &self.registry, node: Some(&target), frame: self.frame }));
                });
            });
            output.textures_delta.clear();
            for action in actions {
                match action {
                    Action::Change(change) => self.said = change.and_then(|t| self.editor.apply(t).map_err(|e| e.to_string())).err().or(self.said.take()),
                    Action::Seek(frame) => self.frame = frame,
                    Action::Say(text) => self.said = Some(text),
                    Action::Select(target) => self.node = target.id,
                }
            }
        }
        fn drag(&mut self, from: Pos2, to: Pos2, modifiers: Modifiers) {
            let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers };
            self.redraw(vec![Event::PointerMoved(from)], modifiers);
            self.redraw(vec![press(from, true)], modifiers);
            if from != to {
                for i in 1..=6 {
                    self.redraw(vec![Event::PointerMoved(from + (to - from) * i as f32 / 6.0)], modifiers);
                }
            }
            self.redraw(vec![press(to, false)], modifiers);
            self.redraw(vec![], Modifiers::NONE);
        }
        fn keys(&self) -> Vec<Keyframe> {
            self.editor.scene().nodes[&self.node].keys["x"].clone()
        }
        fn at(&self, frame: f32, value: f32) -> Pos2 {
            self.panel.to_screen([frame, value])
        }
    }

    #[test]
    fn keys_and_handles_are_dragged_in_one_step() {
        let mut t = Test::new();
        let before = t.editor.scene().clone();
        // The curve fits in the panel.
        assert!([(0.0, 0.0), (40.0, 100.0)].iter().all(|(f, v)| t.panel.rect.contains(t.at(*f, *v))));
        let (from, to) = (t.at(20.0, 100.0), t.at(25.0, 60.0));
        t.drag(from, to, Modifiers::NONE);
        let key = &t.keys()[1];
        assert!(key.frame == 25 && (key.value - 60.0).abs() < 1.0, "{key:?} {:?}", t.said);
        t.editor.undo();
        assert_eq!(*t.editor.scene(), before);
        t.redraw(vec![], Modifiers::NONE);

        // Shift keeps the frame or the value.
        t.drag(from, to + vec2(0.0, 60.0), Modifiers::SHIFT);
        assert_eq!(t.keys()[1].frame, 20);
        t.editor.undo();
        // Clicking a key shows its handles. Dragging one makes a curve.
        t.drag(from, from, Modifiers::NONE);
        assert_eq!(t.panel.points.len(), 1);
        let keys = t.keys();
        let handle = handles(&keys, 1)[0];
        let place = t.at(20.0 + handle[0], 100.0 + handle[1]);
        t.drag(place, place + vec2(0.0, 40.0), Modifiers::NONE);
        let eases: Vec<Ease> = t.keys().iter().map(|k| k.ease).collect();
        assert_eq!(eases, [Ease::Curve, Ease::Curve, Ease::Smooth], "{:?}", t.said);
        let [left, right] = t.keys()[1].handles;
        assert!(left[1] < -10.0 && right[1] > 0.0);
        t.editor.undo();
        assert_eq!(*t.editor.scene(), before);

        // Passing over another key doesn't lose it.
        t.redraw(vec![], Modifiers::NONE);
        let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        t.redraw(vec![Event::PointerMoved(from)], Modifiers::NONE);
        t.redraw(vec![press(from, true)], Modifiers::NONE);
        for frame in [30.0, 40.0, 45.0] {
            let at = t.at(frame, 100.0);
            t.redraw(vec![Event::PointerMoved(at)], Modifiers::NONE);
        }
        let end = t.at(45.0, 100.0);
        t.redraw(vec![press(end, false)], Modifiers::NONE);
        assert_eq!(t.keys().iter().map(|k| k.frame).collect::<Vec<_>>(), [0, 40, 45]);
    }

    #[test]
    fn a_curve_gets_keys_by_double_click_and_loses_them_by_x() {
        let mut t = Test::new();
        let middle = t.keys()[0].value.midpoint(t.keys()[1].value);
        let at = t.at(10.0, middle);
        let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        t.redraw(vec![Event::PointerMoved(at)], Modifiers::NONE);
        t.time -= 0.45;
        for pressed in [true, false, true, false] {
            t.redraw(vec![press(at, pressed)], Modifiers::NONE);
            t.time -= 0.45;
        }
        t.redraw(vec![], Modifiers::NONE);
        assert_eq!(t.keys().iter().map(|k| k.frame).collect::<Vec<_>>(), [0, 10, 20, 40], "{:?}", t.said);
        assert!((t.keys()[1].value - middle).abs() < 0.5);
        let key = |key, pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        t.redraw(vec![key(Key::X, true)], Modifiers::NONE);
        assert_eq!(t.keys().len(), 3);
        // A box takes several.
        let (from, to) = (t.at(15.0, 100.0) - vec2(0.0, 25.0), t.at(42.0, 100.0) + vec2(0.0, 20.0));
        t.drag(from, to, Modifiers::NONE);
        assert_eq!(t.panel.points.len(), 2);
        // The ruler moves to another frame.
        let place = pos2(t.at(30.0, 0.0).x, t.panel.rect.top() - 8.0);
        t.drag(place, place, Modifiers::NONE);
        assert_eq!(t.frame, 30);
    }

    #[test]
    fn a_layer_stands_for_the_effect_on_it() {
        let mut e = Editor::new(Scene::new("Shot", 48));
        let (t, layer) = cmd::add_layer(e.scene(), &Id::root(), "bounce").unwrap();
        e.apply(t).unwrap();
        let (t, _) = cmd::add_effect(e.scene(), &layer, Node::new("core.transform"), 0).unwrap();
        e.apply(t).unwrap();
        let (block, registry) = (e.scene().layers[&layer].blocks[0].clone(), Registry::builtin());
        let node = e.scene().blocks[&block].places.clone();
        e.apply(cmd::resize_block(e.scene(), &block, 10).unwrap()).unwrap();
        // Also after its block.
        for frame in [0, 30] {
            let look = Look { scene: e.scene(), registry: &registry, node: None, frame };
            let all = functions(look, &Target { id: layer.clone(), layer: None });
            assert!(all.iter().any(|f| f.name == "x" && *f.node == node), "frame {frame}");
        }
    }

    #[test]
    fn steps_are_round_numbers() {
        for (zoom, size, is) in [(1.0, 30.0, 50.0), (10.0, 30.0, 5.0), (0.01, 30.0, 5000.0), (40.0, 30.0, 1.0), (400.0, 30.0, 0.1)] {
            assert!((spacing(zoom, size) - is).abs() < is * 1e-3, "{zoom}: {}", spacing(zoom, size));
        }
        assert_eq!((short(0.5), short(-0.0001), short(120.0)), ("0.5".into(), "0".into(), "120".into()));
    }
}
