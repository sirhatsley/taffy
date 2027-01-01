//! Tools, and controls over the picture, for the selected node. Which ones there
//! are comes from the node type: see `NodeKind::tools`, `NodeKind::overlay` and
//! `Setting::control`. Drawing strokes goes through here like everything else.

use crate::fields;
use crate::picker::Picker;
use crate::viewport::PenEvent;
use eframe::egui::{self, Color32, CursorIcon, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use std::collections::BTreeMap;
use studio_compiler::{
    Action, Changes as NodeChanges, Compiler, Control, Drag, FieldInput, FieldKind, Gesture, Handle, Icon, Input, Job, Look, MapResult, NodeKind,
    Overlay, Pointer, Route, Setting, Style, Tool, Use,
};
use studio_model::json::{Object, Value};
use studio_model::{ColorModel, Ease, Effect, Id, Scene, Transaction, commands as cmd};

/// How close to a handle counts as on it, in points.
const REACH: f32 = 13.0;
const COLOR: Color32 = crate::theme::ACCENT;
/// Settings that are animated, with and without a key on this frame.
pub const KEYED: Color32 = Color32::from_rgb(255, 210, 70);
pub const MOVING: Color32 = Color32::from_rgb(110, 190, 120);
/// Guides: generated lines, lines drawn by hand, and closed gaps.
const GENERATED: Color32 = Color32::from_rgb(80, 200, 255);
const DRAWN: Color32 = Color32::from_rgb(255, 170, 60);
const CLOSED: Color32 = Color32::from_rgb(110, 255, 120);

pub fn diamond(at: Pos2, size: f32, fill: Color32, line: Stroke) -> Shape {
    let points = [vec2(0.0, -size), vec2(size, 0.0), vec2(0.0, size), vec2(-size, 0.0)];
    Shape::convex_polygon(points.map(|p| at + p).to_vec(), fill, line)
}

/// How a setting is animated on this frame.
#[derive(Clone, Copy, PartialEq)]
pub enum State {
    Still,
    /// Animated, without a key here.
    Between,
    /// With a key here, of some type.
    Key(Ease),
}

impl State {
    pub fn is_key(self) -> bool {
        matches!(self, State::Key(_))
    }
}

/// The name of a type of keyframe, and what it does.
pub fn ease_name(ease: Ease) -> (&'static str, &'static str) {
    match ease {
        Ease::Smooth => ("Smooth", "Goes to the next keyframe gently, without sudden turns"),
        Ease::Sharp => ("Sharp", "Goes to the next keyframe in a straight line"),
        Ease::Hold => ("Hold", "Stays the same until the next keyframe"),
        Ease::Curve => ("Curve", "Goes along a curve with handles, which the Function Editor has"),
        Ease::Expression => ("Expression", "Follows a formula until the next keyframe. Type it in the Function Editor"),
    }
}

/// Each type has its own shape: round, a diamond, a square, round with handles,
/// and a triangle.
pub fn paint_key(painter: &Painter, at: Pos2, size: f32, ease: Ease, fill: Color32, line: Stroke) {
    match ease {
        Ease::Smooth => drop(painter.circle(at, size * 0.86, fill, line)),
        Ease::Sharp => drop(painter.add(diamond(at, size * 1.05, fill, line))),
        Ease::Hold => drop(painter.rect(Rect::from_center_size(at, Vec2::splat(size * 1.55)), 1.0, fill, line, egui::StrokeKind::Middle)),
        Ease::Curve => {
            let color = if fill == Color32::TRANSPARENT { line.color } else { fill };
            painter.hline(at.x - size * 1.6..=at.x + size * 1.6, at.y, Stroke::new((size * 0.3).max(1.0), color));
            painter.circle(at, size * 0.74, fill, line);
        }
        Ease::Expression => {
            let points = [vec2(-0.95, -0.95), vec2(1.15, 0.0), vec2(-0.95, 0.95)];
            painter.add(Shape::convex_polygon(points.map(|p| at + p * size).to_vec(), fill, line));
        }
    }
}

/// The types to choose from, in a menu. `now` is the one that is chosen.
pub fn ease_menu(ui: &mut Ui, now: Option<Ease>, all: &[Ease]) -> Option<Ease> {
    let mut picked = None;
    for ease in all.iter().copied() {
        let (name, hint) = ease_name(ease);
        let button = ui.add(egui::Button::new(format!("      {name}")).selected(now == Some(ease)).min_size(vec2(130.0, 0.0)));
        let at = pos2(button.rect.left() + 14.0, button.rect.center().y);
        let fill = if now == Some(ease) { crate::theme::ON_ACCENT } else { KEYED };
        paint_key(ui.painter(), at, 5.0, ease, fill, Stroke::NONE);
        if button.on_hover_text(hint).clicked() {
            picked = Some(ease);
            ui.close();
        }
    }
    picked
}

/// What a keyframe holds.
#[derive(Clone)]
pub enum Now {
    Number(f32),
    List(std::sync::Arc<[f32]>),
}

/// What the diamond of a setting does: a click adds or removes a keyframe, and
/// the right button has the types.
pub fn key_clicks(response: &egui::Response, scene: &Scene, effect: &Effect, setting: &str, now: Now) -> Option<Result<Transaction, cmd::Refused>> {
    let state = state(effect, setting);
    if response.clicked() {
        return Some(toggle_key(scene, effect, setting, &now));
    }
    // Markers have no types.
    if scene.is_marked(effect.node, setting) {
        return None;
    }
    let on = if let State::Key(ease) = state { Some(ease) } else { None };
    let mut picked = None;
    response.context_menu(|ui| {
        ui.weak(if on.is_some() { "Keyframe type" } else { "Add a keyframe" });
        picked = ease_menu(ui, on, if matches!(now, Now::List(_)) { &Ease::FOR_LISTS } else { &Ease::ALL });
    });
    let ease = picked?;
    let set = |s: &Scene| cmd::set_ease(s, &[(effect.id.clone(), effect.frame)], Some(setting), ease);
    Some(if on.is_some() { set(scene) } else { toggle_key(scene, effect, setting, &now).and_then(|t| t.then(scene, set)) })
}

pub fn state(effect: &Effect, setting: &str) -> State {
    match effect.node.keys.get(setting) {
        None => State::Still,
        Some(keys) => keys.iter().find(|k| k.frame == effect.frame).map_or(State::Between, |k| State::Key(k.ease)),
    }
}

pub fn paint_state(painter: &Painter, at: Pos2, size: f32, state: State, hovered: bool) {
    let (ease, fill, line) = match state {
        State::Key(ease) => (ease, KEYED, KEYED),
        State::Between => (Ease::Sharp, Color32::TRANSPARENT, MOVING),
        State::Still => (Ease::Sharp, Color32::TRANSPARENT, Color32::from_white_alpha(if hovered { 200 } else { 70 })),
    };
    paint_key(painter, at, size, ease, fill, Stroke::new(1.5, line));
}

pub fn state_hint(state: State) -> &'static str {
    match state {
        State::Still => "Add a keyframe here. After that, changing the value on other frames adds more",
        State::Between => "Animated. Click to add a keyframe on this frame. The right button has the types",
        State::Key(_) => "Click to remove the keyframe on this frame. Right-click to change its type",
    }
}

/// Adds the key on this frame, or removes the one that is there.
pub fn toggle_key(scene: &Scene, effect: &Effect, setting: &str, now: &Now) -> Result<Transaction, cmd::Refused> {
    if state(effect, setting).is_key() {
        return cmd::remove_keys(scene, &[(effect.id.clone(), effect.frame)], Some(setting));
    }
    match now {
        Now::Number(value) => cmd::add_keys(scene, effect.id, &[(setting, *value)], effect.frame),
        Now::List(list) => cmd::add_list_key(scene, effect.id, setting, list, effect.frame),
    }
}

/// The node that tools and controls are for.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// A layer with an effect, or a node in the graph.
    pub id: Id,
    /// For a node inside a drawing, the layer that shows the drawing.
    pub layer: Option<Id>,
}

impl Target {
    pub fn effect<'a>(&'a self, scene: &'a Scene, frame: i32) -> Option<Effect<'a>> {
        match &self.layer {
            Some(layer) => scene.effect_inside(layer, &self.id, frame),
            None => scene.effect_at(&self.id, frame),
        }
    }
    pub fn route(&self, compiler: &Compiler, scene: &Scene, frame: i32) -> Result<Route, String> {
        match &self.layer {
            Some(layer) => compiler.route_inside(scene, layer, &self.id, frame),
            None => compiler.route(scene, &self.id, frame),
        }
    }
}

/// How long the pointer has to rest on a handle to show what it does, in seconds.
const LABEL_DELAY: f64 = 0.8;
const UNCONNECTED: &str = "This isn't connected to the picture yet. Select it in the graph and press F, or pull a wire out of it";

const NOTHING: &str = "There is nothing to draw on here. Press N for a new drawing, or select a layer with drawings";
const NO_TIMING: &str = "This node has no drawings yet. Connect the Timing of a Brush node to it in the graph";

/// The layer with the Brush node that a node in the graph gets its timing from.
fn follows(scene: &Scene, target: &Target, frame: i32) -> Option<Id> {
    let node = scene.nodes.get(&target.id).filter(|n| n.own.is_some() && n.drawing.is_none())?;
    let now = scene.follows(&target.id, frame).map(|f| f.0);
    let drawings = scene.drawings_for(&target.id);
    let any = || scene.layers.keys().find(|l| scene.placed_on(l).into_iter().any(|p| scene.drawing_of(p).is_some_and(|d| drawings.contains(&d))));
    node.draws().then(|| now.or_else(any).cloned()).flatten()
}

/// How long after a press another one makes it a double press, in seconds, and
/// how far away it can be, in points.
const DOUBLE: (f64, f32) = (0.35, 8.0);

/// Everything that tools need to know.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub compiler: &'a Compiler,
    pub scene: &'a Scene,
    pub models: &'a BTreeMap<Id, ColorModel>,
    /// The frame that the target is on, which is an earlier one than that of the scene
    /// where its picture is held. Tools change what is there.
    pub frame: i32,
    /// The frame that the scene shows. The way from the picture to the target starts
    /// with it.
    pub now: i32,
    pub target: Option<&'a Target>,
    /// The layer and the part, if the node is part of a drawing. There can be one on
    /// frames where the layer is empty. See `Node::part`.
    pub part: Option<(&'a Id, &'a str)>,
    /// Whether drawing on a held or empty frame starts a new drawing.
    pub auto_create: bool,
    /// The settings of the node's tools.
    pub values: &'a Object,
    /// The tool that is being used.
    pub tool: Option<&'a str>,
    /// The size of a pixel and of a point on the screen, in the picture.
    pub pixel: f32,
    pub point: f32,
}

impl<'a> Context<'a> {
    pub fn usage(&self, scene: &'a Scene, scale: f32) -> Use<'a> {
        Use { scene, colors: self.models, unit: self.point * scale, scale, pixel: self.pixel, pointer: None, tool_values: self.values, tool: self.tool }
    }
}

/// The keys and the mouse, for when events come in.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keys {
    pub shift: bool,
    pub ctrl: bool,
    /// Now, in seconds.
    pub time: f64,
    /// Where the pointer is on the screen.
    pub at: Pos2,
}

/// What came of the events.
#[derive(Default)]
pub struct Out {
    pub changes: Vec<Result<Transaction, String>>,
    pub say: Option<String>,
    /// Something was pressed, so playback should stop.
    pub pressed: bool,
    /// What shows until the gesture ends is different now.
    pub preview: bool,
    /// Asks for a new drawing on this frame.
    pub new_drawing: bool,
    /// Work that a node asked for.
    pub job: Option<(Target, Job)>,
    /// A layer that was added with a drawing on it, and the part to go on with.
    pub added: Option<(Id, String)>,
    /// New values for settings of tools, and the type of node they are for.
    pub settings: Option<(String, Object)>,
}

/// Something from the node, where it is on the screen.
struct Shown {
    at: Pos2,
    from: Option<Pos2>,
    /// Where it is in the picture.
    picture: [f32; 2],
    handle: Handle,
}

/// What a press is for.
enum What {
    /// The ID of the handle, and from where it was grabbed to its middle, in the
    /// picture.
    Handle(usize, [f32; 2]),
    /// The node gets every event.
    Pointer,
    /// The node gets the whole gesture.
    Gesture(Box<dyn Gesture>),
}

/// Something from a press to a release. It keeps the frame and the way to the
/// node that it started with.
struct Held {
    what: What,
    /// The scene with every change so far.
    scene: Scene,
    /// Makes a new drawing, until the first change includes it.
    new: Option<Transaction>,
    target: Target,
    /// See `Context::frame` and `Context::now`.
    frame: i32,
    now: i32,
    route: Route,
    /// How much larger things are in the node's output than in the picture.
    scale: f32,
    /// Makes everything until the button is released one step.
    step: Id,
    last: [f32; 2],
    /// A stroke that isn't in the scene yet, and lines over the picture.
    stroke: Option<studio_model::Stroke>,
    lines: Vec<studio_compiler::Line>,
}

#[derive(Default)]
pub struct Controls {
    /// A key for the setting that is being dragged, which makes that one step.
    step: Option<Id>,
    held: Option<Held>,
    lines: Vec<(Vec<Pos2>, Style)>,
    shown: Vec<Shown>,
    /// The handle that the pointer is on.
    near: Option<usize>,
    /// Since when, in seconds.
    since: Option<f64>,
    /// The tool that the user picked, and the node it belongs to.
    picked: Option<(Id, &'static str)>,
    /// Tools that stay picked, for each type of node.
    kept: BTreeMap<String, &'static str>,
    /// Whether the effect is in the picture.
    connected: bool,
    /// The tool that is used now. There is no node on an empty frame.
    tool: Option<(Option<Id>, Tool)>,
    /// When and where the last press was.
    pressed: Option<(f64, Pos2)>,
    /// A field that is being edited, and its text.
    editing: Option<(String, String)>,
}

/// How much larger things are at the start of a route than in the picture.
pub fn growth(compiler: &Compiler, route: &Route, p: [f32; 2]) -> Result<f32, String> {
    let name = |node: &str| compiler.registry().newest(node).map_or(node.to_string(), |t| t.label().to_string());
    let map = |p| compiler.to_drawing(route, p);
    let origin = map(p).map_err(|(why, node)| match why {
        MapResult::Unsupported => format!("Tools can't work through {}, which changes this layer", name(node)),
        MapResult::Ambiguous => format!("This doesn't work here: {} shows several parts of the drawing at this point", name(node)),
        _ => format!("This doesn't work here: {} shows nothing of the drawing at this point", name(node)),
    })?;
    // How the size of things changes on the way to the drawing.
    let scale = match (map([p[0] + 1.0, p[1]]), map([p[0], p[1] + 1.0])) {
        (Ok(x), Ok(y)) => {
            let (x, y) = ([x[0] - origin[0], x[1] - origin[1]], [y[0] - origin[0], y[1] - origin[1]]);
            (x[0] * y[1] - x[1] * y[0]).abs().sqrt()
        }
        _ => 1.0,
    };
    Ok(if scale.is_finite() && scale > 0.0 { scale } else { 1.0 })
}

/// A node of the drawing that a layer shows on a frame. See `Node::part`.
pub fn part_of(scene: &Scene, layer: &Id, part: &str, frame: i32) -> Option<Target> {
    let places = &scene.active_block(layer, frame)?.block.places;
    let nodes = if scene.nodes.contains_key(places) { vec![places] } else { scene.nodes_in(places) };
    let id = nodes.into_iter().find(|n| scene.nodes.get(n).is_some_and(|n| n.drawing.is_some() && n.part() == part))?;
    Some(Target { id: id.clone(), layer: Some(layer.clone()) })
}

fn find_tool(kind: &NodeKind, name: &str) -> Option<Tool> {
    kind.tools().iter().find(|t| t.name == name).copied()
}

impl Controls {
    /// Whether the pointer is on a handle or something is being dragged.
    pub fn busy(&self) -> bool {
        self.held.is_some() || self.near.is_some()
    }
    pub fn holding(&self) -> bool {
        self.held.is_some()
    }
    /// Whether Enter and Escape mean something to the tool.
    pub fn takes_keys(&self) -> bool {
        self.held.is_some() || self.tool().is_some_and(|t| !t.stays)
    }
    /// The tool that is used now.
    pub fn tool(&self) -> Option<&Tool> {
        self.tool.as_ref().map(|t| &t.1)
    }
    /// Picks a tool of a type of node. `node` is the one that is selected.
    pub fn pick(&mut self, kind: &NodeKind, node: Option<&Id>, tool: &Tool) {
        if tool.stays {
            self.kept.insert(kind.id().into(), tool.name);
            self.picked = None;
        } else {
            self.picked = node.map(|id| (id.clone(), tool.name));
        }
    }

    /// Goes back to the first tool of a type of node.
    pub fn forget(&mut self, kind: &str) {
        self.kept.remove(kind);
    }

    /// What shows instead of the scene during a gesture: the scene with what was
    /// done so far, and a stroke in front of a cel.
    pub fn preview(&self) -> Option<(&Scene, Option<(&Id, &studio_model::Stroke)>)> {
        let held = self.held.as_ref().filter(|h| matches!(h.what, What::Gesture(_)))?;
        let cel = held.target.effect(&held.scene, held.frame)?.cel;
        Some((&held.scene, cel.zip(held.stroke.as_ref())))
    }

    /// Finds out which of the node's own tools is used now, if any. Returns
    /// whether that changed the picture.
    pub fn choose_tool(&mut self, compiler: &mut Compiler, scene: &Scene, kind: Option<(&str, u32)>, effect: Option<&Effect>) -> bool {
        if self.held.is_some() {
            return false;
        }
        // Selecting something else ends it. Playing only pauses it.
        if effect.is_some_and(|e| self.picked.as_ref().is_some_and(|p| p.0 != *e.id)) {
            self.picked = None;
        }
        let tool = kind.and_then(|(id, version)| {
            let kind = compiler.registry().get(id, version)?;
            let picked = effect.and_then(|e| self.picked.as_ref().filter(|p| p.0 == *e.id));
            let first = || match effect {
                Some(effect) => compiler.first_tool(&Use::new(scene), effect),
                // The tools of a drawing are there even if the frame is empty.
                None => kind.tools().iter().find(|t| t.stays).map(|t| t.name),
            };
            let name = picked.map(|p| p.1).or_else(|| self.kept.get(id).copied()).or_else(first)?;
            Some((effect.map(|e| e.id.clone()), find_tool(kind, name)?))
        });
        if tool == self.tool {
            return false;
        }
        let shows = |tool: &Option<(Option<Id>, Tool)>| tool.as_ref().is_some_and(|t| !t.1.stays);
        let changed = shows(&tool) || shows(&self.tool);
        compiler.set_tool(tool.as_ref().and_then(|(id, tool)| Some((id.clone()?, tool.name.into()))));
        self.tool = tool;
        self.editing = None;
        changed
    }

    /// The buttons of a node's tools, and the settings of the one in use. New
    /// values go into `values`.
    #[expect(clippy::too_many_arguments)]
    pub fn toolbar(&mut self, ui: &mut Ui, picker: &mut Picker, cx: &Context, kind: &NodeKind, moving: bool, new_values: &mut Object, out: &mut Out) -> bool {
        let mut picked = false;
        let effect = cx.target.and_then(|t| t.effect(cx.scene, cx.frame));
        let none = vec![];
        let params = effect.as_ref().map_or(&none, |e| &e.node.params);
        for tool in kind.tools() {
            let on = !moving && self.tool().is_some_and(|t| t.name == tool.name);
            let keys = kind.interact().tool_key(params, tool).map_or(String::new(), |k| format!(" ({k})"));
            if tool_button(ui, &tool.icon, tool.label, on).on_hover_text(format!("{}{keys}\n{}", tool.label, tool.hint)).clicked() {
                if on && !tool.stays {
                    self.picked = None;
                } else {
                    self.pick(kind, effect.as_ref().map(|e| e.id), tool);
                }
                picked = true;
            }
        }
        let tool = self.tool().copied().filter(|_| !moving);
        let settings = tool.map_or(&[][..], |t| t.settings);
        if !settings.is_empty() {
            crate::theme::divider(ui);
        }
        let swatches = cx.compiler.swatches(cx.models);
        for setting in settings {
            let stored = new_values.iter().position(|(key, _)| key == setting.name);
            let label = ui.label(setting.label);
            let new = if let Input::Number { default, min, max, .. } = setting.input {
                let before = stored.and_then(|i| new_values[i].1.as_float().ok()).unwrap_or(default);
                let mut value = before;
                ui.spacing_mut().slider_width = 90.0;
                let slider = egui::Slider::new(&mut value, min..=max).logarithmic(setting.control == Control::Logarithmic).max_decimals(1);
                let slider = ui.add(slider);
                if !setting.hint.is_empty() {
                    slider.on_hover_text(setting.hint);
                }
                (value != before).then(|| Value::float(value))
            } else {
                let key = egui::Id::unique(("tool", kind.id(), setting.name));
                let value = stored.map(|i| new_values[i].1.clone());
                let (response, new) = fields::show(ui, picker, cx.scene, None, cx.compiler.registry(), &swatches, setting, value.as_ref(), key, vec2(34.0, 18.0));
                if let Input::Color { .. } = setting.input {
                    crate::tutorial::mark(ui, "tool color", response.rect.expand(4.0));
                }
                new
            };
            if !setting.hint.is_empty() {
                label.on_hover_text(setting.hint);
            }
            if let Some(new) = new {
                match stored {
                    Some(i) => new_values[i].1 = new,
                    None => new_values.push((setting.name.into(), new)),
                }
            }
        }
        // Something without tools has no other way to start a drawing here.
        if effect.is_none() && kind.in_drawing() && kind.tools().is_empty() {
            out.new_drawing = ui.button("New drawing").on_hover_text("There is no drawing on this frame yet (N)").clicked();
        }
        self.fields(ui, cx, effect.as_ref(), out);
        picked
    }

    /// Buttons and names that a node shows beside its tools.
    fn fields(&mut self, ui: &mut Ui, cx: &Context, effect: Option<&Effect>, out: &mut Out) {
        let (Some(effect), Some(target)) = (effect, cx.target) else { return };
        let with = cx.usage(cx.scene, 1.0);
        let all = cx.compiler.fields(&with, effect);
        if all.is_empty() {
            return;
        }
        crate::theme::divider(ui);
        for field in all {
            let input = match field.kind {
                FieldKind::Note => {
                    ui.weak(&field.label).on_hover_text(&field.hint);
                    None
                }
                FieldKind::Button { enabled, warn } => {
                    let mut text = egui::RichText::new(&field.label);
                    if warn {
                        text = text.color(ui.visuals().warn_fg_color);
                    }
                    ui.add_enabled(enabled, egui::Button::new(text)).on_hover_text(&field.hint).clicked().then_some(FieldInput::Pressed)
                }
                FieldKind::Number { value, min, max } => {
                    ui.label(&field.label).on_hover_text(&field.hint);
                    let mut new = value;
                    let field = ui.add(egui::DragValue::new(&mut new).range(min..=max).max_decimals(0).speed(0.2).update_while_editing(false)).on_hover_text(&field.hint);
                    if !field.dragged() && !ui.input(|i| i.pointer.any_down()) {
                        self.step = None;
                    }
                    (new.round() != value).then_some(FieldInput::Number(new.round()))
                }
                FieldKind::Text { value } => {
                    let mut text = match &self.editing {
                        Some((id, text)) if *id == field.id => text.clone(),
                        _ => value.clone(),
                    };
                    let edit = ui.add(egui::TextEdit::singleline(&mut text).hint_text(&field.label).desired_width(if value.len() > 10 { 180.0 } else { 72.0 })).on_hover_text(&field.hint);
                    if edit.has_focus() {
                        self.editing = Some((field.id.clone(), text));
                        None
                    } else if edit.lost_focus() && self.editing.take_if(|e| e.0 == field.id).is_some() {
                        let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
                        (!cancelled && text != value).then_some(FieldInput::Text(text))
                    } else {
                        None
                    }
                }
            };
            let step = match input {
                // Everything until the button is released is one step.
                Some(FieldInput::Number(_)) if ui.input(|i| i.pointer.any_down()) => self.step.get_or_insert_with(|| Id::new("step")).clone(),
                _ => Id::new("step"),
            };
            if let Some(input) = input {
                let changes = cx.compiler.field(&with, effect, &field.id, &input);
                let (mut scene, mut new) = (cx.scene.clone(), None);
                self.take(cx.compiler, target, [cx.frame, cx.now], &mut scene, &mut new, changes, &step, out);
            }
        }
    }

    /// The panel with a node's settings.
    #[expect(clippy::too_many_arguments)]
    pub fn panel(&mut self, ui: &Ui, picker: &mut Picker, view: Rect, cx: &Context, effect: &Effect, title: &str, out: &mut Out) {
        let Some(kind) = cx.compiler.registry().get(&effect.node.kind, effect.node.kind_version) else { return };
        let settings: Vec<_> = kind.settings().iter().filter(|s| s.control != Control::Hidden).collect();
        let points = cx.compiler.registry().numbers(effect).iter().any(|n| n.1.is_none());
        if settings.is_empty() && !points || view.width() < 160.0 {
            return;
        }
        let area = egui::Area::new(ui.scope_id().with("controls")).order(egui::Order::Middle).fixed_pos(view.min + vec2(10.0, 10.0));
        area.constrain_to(view).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                // What is only set up once shouldn't be in the way of drawing.
                let closed = !kind.tool_defaults().is_empty();
                let label = kind.title(&effect.node.params);
                let title = if title.is_empty() || title.eq_ignore_ascii_case(label) { label.to_string() } else { format!("{title} ({label})") };
                ui.spacing_mut().indent = 0.0;
                ui.visuals_mut().indent_has_left_vline = false;
                egui::CollapsingHeader::new(title).id_salt(("values", closed)).default_open(!closed).show(ui, |ui| self.settings(ui, picker, cx, effect, out));
            });
        });
    }

    /// The settings of a node, over the picture or in a panel. Returns whether
    /// there are any.
    pub fn settings(&mut self, ui: &mut Ui, picker: &mut Picker, cx: &Context, effect: &Effect, out: &mut Out) -> bool {
        let Some(kind) = cx.compiler.registry().get(&effect.node.kind, effect.node.kind_version) else { return false };
        if !ui.input(|i| i.pointer.any_down()) {
            self.step = None;
        }
        let settings: Vec<_> = kind.settings().iter().filter(|s| s.control != Control::Hidden).collect();
        let points = cx.compiler.registry().numbers(effect).iter().any(|n| n.1.is_none());
        let any = !settings.is_empty() || points;
        egui::Grid::new("values").num_columns(3).min_col_width(0.0).spacing([8.0, 4.0]).show(ui, |ui| {
            for setting in settings {
                self.row(ui, picker, cx, effect, setting, out);
                ui.end_row();
            }
            self.points_row(ui, cx, effect, out);
        });
        any
    }

    /// One keyframe button for all the points of an effect.
    fn points_row(&self, ui: &mut Ui, cx: &Context, effect: &Effect, out: &mut Out) {
        let scene = cx.scene;
        let mut points = cx.compiler.registry().numbers(effect);
        points.retain(|n| n.1.is_none());
        if points.is_empty() {
            return;
        }
        let states: Vec<State> = points.iter().map(|p| state(effect, &p.0)).collect();
        let key = states.iter().copied().find(|s| s.is_key());
        let state = key.or(states.contains(&State::Between).then_some(State::Between)).unwrap_or(State::Still);
        let button = key_button(ui, state, "Points");
        let here = [(effect.id.clone(), effect.frame)];
        let mut picked = None;
        if state.is_key() {
            button.context_menu(|ui| picked = ease_menu(ui, None, &Ease::ALL));
        }
        if let Some(ease) = picked {
            let on = points.iter().zip(&states).filter(|p| p.1.is_key()).map(|p| &*p.0.0);
            let none = Ok(Transaction::new("Change keyframe type", vec![]));
            let change = on.fold(none, |t: Result<_, cmd::Refused>, name| t?.then(scene, |s| cmd::set_ease(s, &here, Some(name), ease)));
            out.changes.push(change.map_err(|e| e.to_string()));
        }
        if button.clicked() {
            let change = if state.is_key() {
                let key = [(effect.id.clone(), effect.frame)];
                let mut names = points.iter().zip(&states).filter(|p| p.1.is_key()).map(|p| &*p.0.0);
                let first = cmd::remove_keys(scene, &key, names.next());
                names.fold(first, |t, name| t?.then(scene, |s| cmd::remove_keys(s, &key, Some(name))))
            } else {
                let values: Vec<(&str, f32)> = points.iter().map(|p| (&*p.0, p.2)).collect();
                cmd::add_keys(scene, effect.id, &values, effect.frame)
            };
            out.changes.push(change.map_err(|e| e.to_string()));
        }
        ui.label("Points");
        ui.weak(match state {
            State::Still => "Not animated",
            State::Between => "Animated",
            State::Key(_) => "Keyframe here",
        });
        ui.end_row();
    }

    fn row(&mut self, ui: &mut Ui, picker: &mut Picker, cx: &Context, effect: &Effect, setting: &Setting, out: &mut Out) {
        let text = |e: cmd::Refused| e.to_string();
        let scene = cx.scene;
        let ends = |id: &Id| *id == *effect.id || effect.layer == Some(id);
        let wired = scene.wires.values().any(|w| w.socket == setting.name && !w.is_image() && ![cmd::PEGS, studio_model::IMAGE].contains(&&*w.output) && ends(&w.to));
        let label = |ui: &mut Ui| {
            let label = ui.label(setting.label);
            if !setting.hint.is_empty() {
                label.on_hover_text(setting.hint);
            }
        };
        if wired {
            ui.label("");
            label(ui);
            let value = cx.compiler.input(&cx.usage(scene, 1.0), effect, setting.name);
            let value = if let Some(studio_compiler::Data::Number(n)) = value { format!("{n:.2} from the graph") } else { "From the graph".into() };
            ui.weak(value).on_hover_text("Something is connected to this in the graph");
            return;
        }
        if setting.input == Input::List {
            let now = cx.compiler.registry().lists(effect).into_iter().find(|l| l.0 == setting.name).map(|l| l.1).unwrap_or_default();
            let state = state(effect, setting.name);
            let button = key_button(ui, state, setting.label);
            out.changes.extend(key_clicks(&button, scene, effect, setting.name, Now::List(now)).map(|t| t.map_err(text)));
            label(ui);
            ui.weak(list_state(state));
            return;
        }
        let Input::Number { default, min, max, speed } = setting.input else {
            ui.label("");
            label(ui);
            let stored = effect.node.params.iter().find(|(key, _)| key == setting.name).map(|(_, v)| v);
            let key = egui::Id::unique(("panel", effect.id.as_str(), setting.name));
            let size = if matches!(setting.input, Input::Switch { .. }) { Vec2::splat(18.0) } else { vec2(150.0, 18.0) };
            let (_, new) = fields::show(ui, picker, scene, Some(effect.id), cx.compiler.registry(), &cx.compiler.swatches(cx.models), setting, stored, key, size);
            if let Some(new) = new {
                let step = picker.step(ui);
                let change = cmd::set_param(scene, effect.id, setting.name, new).map_err(text);
                out.changes.push(change.map(|t| if let Some(step) = step { t.merged(&step) } else { t }));
            }
            return;
        };
        let before = cx.compiler.number(&cx.usage(scene, 1.0), effect, setting.name, default);
        let state = state(effect, setting.name);
        if !setting.animates {
            ui.label("");
        } else {
            let button = key_button(ui, state, setting.label);
            out.changes.extend(key_clicks(&button, scene, effect, setting.name, Now::Number(before)).map(|t| t.map_err(text)));
        }
        label(ui);
        let mut value = before;
        let response = if matches!(setting.control, Control::Slider | Control::Logarithmic) {
            ui.spacing_mut().slider_width = 160.0;
            let slider = egui::Slider::new(&mut value, min..=max).logarithmic(setting.control == Control::Logarithmic);
            ui.add(slider.clamping(egui::SliderClamping::Edits).max_decimals(3))
        } else {
            let drag = egui::DragValue::new(&mut value).speed(speed).range(min..=max).clamp_existing_to_range(false);
            ui.add(drag.max_decimals(if setting.animates && setting.marked.is_none() { 3 } else { 0 }).update_while_editing(false))
        };
        if value != before {
            let down = ui.input(|i| i.pointer.any_down()) && (response.dragged() || response.is_pointer_button_down_on());
            let change = cmd::set_values(scene, effect.id, &[(setting.name, value)], Some(effect.frame)).map_err(text);
            // Everything until the button is released is one step.
            let step = down.then(|| self.step.get_or_insert_with(|| Id::new("step")).clone());
            out.changes.push(change.map(|t| if let Some(step) = step { t.merged(&step) } else { t }));
        }
    }

    /// Finds the lines and handles, and which one the pointer is on. `place`
    /// goes from the picture to the screen. The pointer comes as both.
    pub fn find(&mut self, cx: &Context, place: impl Fn([f32; 2]) -> Pos2, pointer: Option<(Pos2, [f32; 2])>) {
        self.lines.clear();
        self.shown.clear();
        self.near = None;
        // During a gesture, the view follows what it did so far.
        let (scene, target) = match &self.held {
            Some(held) => (&held.scene, Some(&held.target)),
            None => (cx.scene, cx.target),
        };
        let found = target.and_then(|t| Some((t.effect(scene, cx.frame)?, t.route(cx.compiler, scene, cx.now).ok()?)));
        self.connected = found.is_some();
        let Some((effect, route)) = found else { return };
        let scale = growth(cx.compiler, &route, pointer.map_or([0.0; 2], |p| p.1)).unwrap_or(1.0);
        let there = pointer.and_then(|p| cx.compiler.to_drawing(&route, p.1).ok());
        let mut overlay: Overlay = cx.compiler.overlay(&Use { pointer: there, ..cx.usage(scene, scale) }, &effect);
        if let Some(held) = &self.held {
            overlay.lines.extend(held.lines.iter().cloned());
        }
        let picture = |p| cx.compiler.to_picture(&route, p).ok();
        for line in overlay.lines {
            // Parts that don't show in the picture leave a gap.
            let points: Vec<Option<Pos2>> = line.points.into_iter().map(|p| picture(p).map(&place)).collect();
            let parts = points.split(Option::is_none).map(|part| part.iter().flatten().copied().collect::<Vec<_>>());
            self.lines.extend(parts.filter(|p| p.len() > 1).map(|p| (p, line.style)));
        }
        for handle in overlay.handles {
            let Some(at) = picture(handle.at) else { continue };
            let from = handle.from.and_then(picture).map(&place);
            self.shown.push(Shown { at: place(at), from, picture: at, handle });
        }
        let distance = |i: &usize| pointer.map_or(f32::MAX, |p| self.shown[*i].at.distance(p.0));
        let nearest = (0..self.shown.len()).min_by(|a, b| distance(a).total_cmp(&distance(b)));
        self.near = nearest.filter(|i| distance(i) < REACH);
        if self.near.is_none() || self.held.is_some() {
            self.since = None;
        }
    }

    /// Call instead of `find` when there is nothing to show over the picture.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.shown.clear();
        (self.near, self.since, self.connected) = (None, None, false);
    }

    /// Whether a gesture is going on, which can do something without the pen
    /// moving.
    pub fn flows(&self) -> bool {
        self.held.as_ref().is_some_and(|h| matches!(h.what, What::Gesture(_)))
    }

    /// The scene and the node to change. For a drawing, `draws` can start a new
    /// one. Explains why if there is nothing to change.
    fn begin(cx: &Context, draws: bool) -> Result<(Scene, Option<Transaction>, Target), String> {
        let (mut scene, mut new, mut target) = (cx.scene.clone(), None, cx.target.cloned());
        if let Some((layer, kind)) = cx.part {
            let (change, _) = cmd::cel_for_stroke(&scene, layer, cx.frame, cx.auto_create && draws).map_err(|e| match e {
                cmd::Refused::NoBlock if draws => "This layer is empty on this frame. Press N for a new drawing, or turn on Auto-create".into(),
                cmd::Refused::NoBlock => "This layer is empty on this frame".into(),
                cmd::Refused::NotDrawn(name) if draws => format!("The drawing \"{name}\" doesn't exist yet. Press N to make it, or turn on Auto-create"),
                cmd::Refused::NotADrawing => "This layer holds an effect. Select a layer with drawings".to_string(),
                e => e.to_string(),
            })?;
            if !change.edits.is_empty() {
                scene = scene.with(&change);
                new = Some(change);
            }
            target = part_of(&scene, layer, kind, cx.frame);
        } else if let Some(layer) = target.as_ref().and_then(|t| follows(&scene, t, cx.frame)) {
            // It has the drawings of a layer, too, without being on it.
            let change = cmd::cel_for_stroke(&scene, &layer, cx.frame, cx.auto_create && draws).map_err(|e| e.to_string())?.0;
            if !change.edits.is_empty() {
                scene = scene.with(&change);
                new = Some(change);
            }
        }
        Ok((scene, new, target.ok_or(NOTHING)?))
    }

    /// Changes the selected node in some other way than with a tool.
    pub fn change(&mut self, cx: &Context, draws: bool, out: &mut Out, change: impl FnOnce(&Use, &Effect) -> NodeChanges) {
        let (mut scene, mut new, target) = match Self::begin(cx, draws) {
            Ok(begun) => begun,
            Err(e) => return out.say = Some(e),
        };
        let Some(changes) = target.effect(&scene, cx.frame).map(|e| change(&cx.usage(&scene, 1.0), &e)) else { return };
        self.take(cx.compiler, &target, [cx.frame, cx.now], &mut scene, &mut new, changes, &Id::new("step"), out);
    }

    /// Starts something at a point in the picture, or explains why it can't.
    fn start(cx: &Context, p: [f32; 2], draws: bool) -> Result<Held, String> {
        let (scene, new, target) = Self::begin(cx, draws)?;
        let route = target.route(cx.compiler, &scene, cx.now).map_err(|e| format!("This doesn't work here: {e}"))?;
        let scale = growth(cx.compiler, &route, p)?;
        let (what, step) = (What::Pointer, Id::new("step"));
        Ok(Held { what, scene, new, target, frame: cx.frame, now: cx.now, route, scale, step, last: p, stroke: None, lines: vec![] })
    }

    /// Handles what the pen did. With `moving`, only handles count.
    pub fn events(&mut self, cx: &Context, events: Vec<PenEvent>, keys: Keys, moving: bool, out: &mut Out) {
        // A fast pen moves often between two redraws. For handles and simple
        // tools, only the last position counts. Gestures get all of them.
        let mut last = None;
        for event in events {
            if let (PenEvent::Move(p, pressure), Some(held)) = (event, &self.held)
                && !matches!(held.what, What::Gesture(_))
            {
                last = Some((p, pressure));
                continue;
            }
            if let Some((p, pressure)) = last.take() {
                self.move_to(cx, p, pressure, keys, out);
            }
            match event {
                PenEvent::Down(p, pressure) if self.held.is_none() => self.press(cx, p, pressure, keys, moving, out),
                PenEvent::Down(..) => {}
                PenEvent::Move(p, pressure) => self.move_to(cx, p, pressure, keys, out),
                PenEvent::Up => self.release(cx, Action::Release, keys, out),
                PenEvent::Cancel => self.release(cx, Action::Cancel, keys, out),
            }
        }
        if let Some((p, pressure)) = last {
            self.move_to(cx, p, pressure, keys, out);
        }
        self.refresh(cx, out);
    }

    /// Asks a gesture what to show.
    fn refresh(&mut self, cx: &Context, out: &mut Out) {
        let Some(held) = &mut self.held else { return };
        let What::Gesture(gesture) = &mut held.what else { return };
        let scene = held.scene.clone();
        let Some(effect) = held.target.effect(&scene, held.frame) else { return };
        let preview = cx.compiler.gesture_preview(&cx.usage(&scene, held.scale), &effect, &mut **gesture);
        if let (Some(art), Some(cel)) = (preview.art, effect.cel)
            && let Ok(change) = cmd::draw(&scene, cel, effect.node.own.as_deref(), "", art)
        {
            held.scene = scene.with(&change);
            out.preview = true;
        }
        if let Some(new) = preview.change
            && let Ok(change) = cmd::change_node(&scene, effect.id, &new, effect.frame)
        {
            held.scene = scene.with(&change);
            out.preview = true;
        }
        out.preview |= preview.stroke != held.stroke;
        (held.stroke, held.lines) = (preview.stroke, preview.lines);
    }

    /// Enter and Escape, for a tool that waits for them.
    pub fn accept(&mut self, cx: &Context, action: Action, keys: Keys, out: &mut Out) {
        if self.held.is_some() {
            if action == Action::Cancel {
                self.release(cx, action, keys, out);
            }
            return;
        }
        // Tools of drawings have nothing to finish.
        if self.tool().is_none_or(|t| t.stays) {
            return;
        }
        let Some(target) = cx.target else { return };
        let mut scene = cx.scene.clone();
        let Some(effect) = target.effect(cx.scene, cx.frame) else { return };
        let pointer = Pointer { action, at: [0.0; 2], pressure: None, shift: keys.shift, ctrl: keys.ctrl };
        let changes = cx.compiler.pointer(&cx.usage(cx.scene, 1.0), &effect, &pointer);
        self.take(cx.compiler, target, [cx.frame, cx.now], &mut scene, &mut None, changes, &Id::new("step"), out);
    }

    fn press(&mut self, cx: &Context, p: [f32; 2], pressure: Option<f32>, keys: Keys, moving: bool, out: &mut Out) {
        out.pressed = true;
        let double = self.pressed.take().is_some_and(|(time, place)| keys.time - time < DOUBLE.0 && place.distance(keys.at) < DOUBLE.1);
        if !double {
            self.pressed = Some((keys.time, keys.at));
        }
        let tool = self.tool().copied().filter(|_| !moving);
        // The second press is on the point that the first one made, if any.
        let near = self.near.and_then(|i| self.shown.get(i)).filter(|_| !(double && tool.is_some_and(|t| !t.stays)));
        if let Some(shown) = near {
            let offset = [0, 1].map(|k| shown.picture[k] - p[k]);
            match Self::start(cx, p, false) {
                Ok(held) => self.held = Some(Held { what: What::Handle(shown.handle.id, offset), ..held }),
                Err(e) => out.say = Some(e),
            }
            return;
        }
        let Some(tool) = tool else {
            if !moving {
                out.say = Some(match cx.target {
                    // Missing a handle shouldn't leave a stroke on some layer.
                    Some(_) => "An effect is selected. Click a layer on the timeline, or right-click here, to draw on something".into(),
                    None => NOTHING.into(),
                });
            }
            return;
        };
        let loose = |t: &&Target| t.layer.is_none() && cx.scene.nodes.get(&t.id).is_some_and(|n| n.own.is_some() && n.drawing.is_none());
        let loose = cx.target.filter(loose);
        if loose.is_some_and(|t| follows(cx.scene, t, cx.frame).is_none()) {
            out.say = Some(NO_TIMING.into());
            return;
        }
        if cx.part.is_none() && loose.is_none() && !self.connected {
            out.say = Some(UNCONNECTED.into());
            return;
        }
        let mut held = match Self::start(cx, p, tool.draws) {
            Ok(held) => held,
            Err(e) => return out.say = Some(e),
        };
        let gesture = held.target.effect(&held.scene, held.frame).and_then(|e| cx.compiler.gesture(&cx.usage(&held.scene, held.scale), &e));
        if let Some(gesture) = gesture {
            held.what = What::Gesture(gesture);
        }
        self.held = Some(held);
        self.point(cx, if double { Action::DoublePress } else { Action::Press }, p, pressure, keys, out);
    }

    fn move_to(&mut self, cx: &Context, p: [f32; 2], pressure: Option<f32>, keys: Keys, out: &mut Out) {
        let Some(held) = &mut self.held else { return };
        held.last = p;
        let What::Handle(handle, offset) = held.what else {
            return self.point(cx, Action::Drag, p, pressure, keys, out);
        };
        let p = [0, 1].map(|k| p[k] + offset[k]);
        // Places that can't be mapped leave the handle at its last valid one.
        let Ok(to) = cx.compiler.to_drawing(&held.route, p) else { return };
        let drag = Drag { handle, to, shift: keys.shift, ctrl: keys.ctrl };
        let changes = held.target.effect(&held.scene, held.frame).map(|e| cx.compiler.drag(&cx.usage(&held.scene, held.scale), &e, &drag));
        self.held_take(cx.compiler, changes, out);
    }

    /// Tells the tool about the pen.
    fn point(&mut self, cx: &Context, action: Action, p: [f32; 2], pressure: Option<f32>, keys: Keys, out: &mut Out) {
        let Some(held) = &mut self.held else { return };
        let at = match cx.compiler.to_drawing(&held.route, p) {
            Ok(at) => at,
            Err((_, node)) => {
                if let What::Gesture(gesture) = &mut held.what
                    && !gesture.outside()
                {
                    let text = format!("The stroke ended where {node} stops showing the drawing");
                    self.release(cx, Action::Release, keys, out);
                    out.say.get_or_insert(text);
                }
                return;
            }
        };
        let pointer = Pointer { action, at, pressure, shift: keys.shift, ctrl: keys.ctrl };
        let Some(effect) = held.target.effect(&held.scene, held.frame) else { return };
        let with = cx.usage(&held.scene, held.scale);
        match &mut held.what {
            What::Gesture(gesture) => cx.compiler.gesture_pen(&with, &effect, &mut **gesture, &[pointer]),
            _ => {
                let changes = cx.compiler.pointer(&with, &effect, &pointer);
                self.held_take(cx.compiler, Some(changes), out);
            }
        }
    }

    fn release(&mut self, cx: &Context, action: Action, keys: Keys, out: &mut Out) {
        let Some(held) = &self.held else { return };
        if let What::Pointer = held.what {
            let last = held.last;
            self.point(cx, action, last, None, keys, out);
        }
        let Some(mut held) = self.held.take() else { return };
        if let What::Gesture(gesture) = held.what {
            out.preview = true;
            if action == Action::Cancel {
                return;
            }
            // A preview may have changed the drawing already, so start over from
            // what the scene has.
            let mut scene = held.new.as_ref().map_or_else(|| cx.scene.clone(), |new| cx.scene.with(new));
            let Some(effect) = held.target.effect(&scene, held.frame) else { return };
            let changes = cx.compiler.gesture_finish(&cx.usage(&scene, held.scale), &effect, gesture);
            self.take(cx.compiler, &held.target.clone(), [held.frame, held.now], &mut scene, &mut held.new, changes, &held.step, out);
        }
    }

    fn held_take(&mut self, compiler: &Compiler, changes: Option<NodeChanges>, out: &mut Out) {
        let (Some(changes), Some(mut held)) = (changes, self.held.take()) else { return };
        self.take(compiler, &held.target, [held.frame, held.now], &mut held.scene, &mut held.new, changes, &held.step, out);
        self.held = Some(held);
    }

    /// Turns what a node wants into changes to the scene.
    #[expect(clippy::too_many_arguments)]
    fn take(&mut self, compiler: &Compiler, target: &Target, frames: [i32; 2], scene: &mut Scene, new: &mut Option<Transaction>, changes: NodeChanges, step: &Id, out: &mut Out) {
        let [frame, _] = frames;
        if changes.say.is_some() {
            out.say = changes.say;
        }
        let base = scene.clone();
        let Some(effect) = target.effect(&base, frame) else { return };
        let mut todo: Vec<Result<Transaction, cmd::Refused>> = vec![];
        if changes.change != cmd::NodeChange::default() {
            todo.push(cmd::change_node(&base, effect.id, &changes.change, effect.frame));
        }
        if let Some(art) = changes.art {
            let label = changes.label.unwrap_or("Change drawing");
            let mut change = effect.cel.ok_or(cmd::Refused::NotADrawing).and_then(|cel| cmd::draw(&base, cel, effect.node.own.as_deref(), label, art));
            // Together with the rest, so that nothing is ever cut without being kept.
            if let Some(more) = changes.new_layer {
                change = change.and_then(|t| t.then(&base, |s| on_new_layer(compiler, s, target, frames, more, out))).map(|t| Transaction { label: label.into(), ..t });
            }
            todo.push(change);
        } else if let Some(more) = changes.new_layer {
            todo.push(on_new_layer(compiler, &base, target, frames, more, out));
        }
        if let Some((from, to)) = changes.rename_peg {
            let layer = effect.layer.ok_or(cmd::Refused::NotADrawing);
            todo.push(layer.and_then(|layer| cmd::rename_peg(&base, layer, &from, &to)));
        }
        // These build on each other, so they come after the rest.
        let rest = NodeChanges { pictures: changes.pictures, length: changes.length, from: changes.from, name: changes.name, ..NodeChanges::none() };
        out.job = changes.job.map(|job| (target.clone(), job)).or(out.job.take());
        for change in todo {
            match change {
                Ok(t) => {
                    *scene = scene.with(&t);
                    // The drawing it is on may be new as well.
                    let t = match new.take() {
                        Some(first) => Transaction { edits: first.edits.into_iter().chain(t.edits).collect(), ..Transaction::new(&t.label, vec![]) },
                        None => t,
                    };
                    out.changes.push(Ok(t.merged(step)));
                }
                Err(e) => return out.changes.push(Err(e.to_string())),
            }
        }
        match rest_of(scene, target, frame, &rest) {
            Ok(None) => {}
            Ok(Some(t)) => {
                *scene = scene.with(&t);
                out.changes.push(Ok(t.merged(step)));
            }
            Err(e) => return out.changes.push(Err(e.to_string())),
        }
        if !changes.settings.is_empty() {
            out.settings = Some((effect.node.kind.clone(), changes.settings));
        }
        if let Some(tool) = changes.tool {
            // One that stays is used for every node of the type.
            let stays = |name: &&'static str| self.tool().is_some_and(|t| t.stays && t.name != *name);
            if let Some(name) = tool.filter(stays) {
                self.kept.insert(effect.node.kind.clone(), name);
                self.picked = None;
            } else {
                self.picked = tool.map(|tool| (effect.id.clone(), tool));
            }
        }
    }

    pub fn paint(&mut self, ui: &Ui, view: Rect, moving: bool) {
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Middle, ui.scope_id())).with_clip_rect(view);
        let dark = Color32::from_black_alpha(170);
        for (points, style) in &self.lines {
            let line = |width: f32, color: Color32, edge: u8| {
                // A dark edge keeps lines visible on any color.
                painter.line(points.clone(), Stroke::new(width + 1.5, Color32::from_black_alpha(edge)));
                painter.line(points.clone(), Stroke::new(width, color));
            };
            match style {
                Style::Main => line(2.0, COLOR, 170),
                Style::Thin => line(1.0, COLOR.gamma_multiply(0.8), 90),
                Style::Guide => line(1.0, GENERATED, 130),
                Style::Drawn => line(1.0, DRAWN, 130),
                Style::Closed => line(2.5, CLOSED, 130),
                Style::Dashed => {
                    painter.extend(Shape::dashed_line(points, Stroke::new(3.0, Color32::from_black_alpha(110)), 6.0, 5.0));
                    painter.extend(Shape::dashed_line(points, Stroke::new(1.5, Color32::from_white_alpha(190)), 6.0, 5.0));
                }
            }
        }
        for shown in &self.shown {
            if let Some(from) = shown.from {
                painter.line_segment([from, shown.at], Stroke::new(3.0, dark));
                painter.line_segment([from, shown.at], Stroke::new(1.5, COLOR));
            }
        }
        let held = self.held.as_ref().and_then(|h| if let What::Handle(id, _) = h.what { Some(id) } else { None });
        for (i, Shown { at, handle, .. }) in self.shown.iter().enumerate() {
            let on = if self.held.is_some() { held == Some(handle.id) } else { self.near == Some(i) };
            let fill = if on { Color32::WHITE } else { COLOR };
            let size = if on { 7.0 } else { 6.0 };
            let line = Stroke::new(1.5, dark);
            match handle.look {
                Look::Resize => drop(painter.rect(Rect::from_center_size(*at, Vec2::splat(size * 1.8)), 1.0, fill, line, egui::StrokeKind::Outside)),
                Look::Turn | Look::Point => drop(painter.circle(*at, size, fill, line)),
                Look::Direction => drop(painter.circle(*at, size - 2.0, fill, line)),
                Look::Move | Look::Peg => {
                    painter.circle(*at, size + 3.0, Color32::from_black_alpha(90), Stroke::new(2.0, fill));
                    let reach = if handle.look == Look::Peg { size + 7.0 } else { size };
                    for d in [vec2(reach, 0.0), vec2(0.0, reach)] {
                        painter.line_segment([*at - d, *at + d], Stroke::new(if handle.look == Look::Peg { 1.5 } else { 2.0 }, fill));
                    }
                }
            }
            if !handle.name.is_empty() {
                let text = painter.layout_no_wrap(handle.name.clone(), egui::FontId::proportional(12.5), Color32::WHITE);
                let corner = *at + vec2(12.0, -10.0 - text.size().y);
                painter.rect_filled(Rect::from_min_size(corner, text.size()).expand2(vec2(4.0, 2.0)), 3.0, dark);
                painter.galley(corner, text, Color32::WHITE);
            }
        }
        let label = |text: &str, corner: &dyn Fn(Vec2) -> Pos2| {
            let text = painter.layout(text.into(), egui::FontId::proportional(12.5), Color32::WHITE, (view.width() - 40.0).max(80.0));
            let corner = corner(text.size()).min(view.max - text.size() - vec2(8.0, 6.0)).max(view.min);
            painter.rect_filled(Rect::from_min_size(corner, text.size()).expand(5.0), 3.0, Color32::from_black_alpha(200));
            painter.galley(corner, text, Color32::WHITE);
        };
        let tool = self.tool().filter(|_| !moving);
        // Drawing needs no instructions. Setting something up does.
        if let Some(tool) = tool.filter(|t| !t.stays) {
            label(if self.connected { tool.hint } else { UNCONNECTED }, &|size| pos2(view.center().x - size.x / 2.0, view.bottom() - size.y - 14.0));
        }
        let near = self.near.filter(|_| self.held.is_none()).and_then(|i| self.shown.get(i));
        if let Some(shown) = near {
            ui.set_cursor_icon(CursorIcon::Grab);
            // Not right away, since it covers the drawing.
            let now = ui.input(|i| i.time);
            let left = LABEL_DELAY - (now - *self.since.get_or_insert(now));
            if left > 0.0 {
                ui.request_repaint_after(std::time::Duration::from_secs_f64(left));
            } else if !shown.handle.label.is_empty() {
                label(&shown.handle.label, &|_| pos2(shown.at.x + 14.0, shown.at.y + 12.0));
            }
        } else if held.is_some() {
            ui.set_cursor_icon(CursorIcon::Grabbing);
        } else if tool.is_some() && ui.rect_contains_pointer(view) {
            ui.set_cursor_icon(CursorIcon::Crosshair);
        }
    }
}

/// Puts art from a node on a new drawing on a layer of its own, where it shows in
/// the same place in the picture.
fn on_new_layer(compiler: &Compiler, scene: &Scene, target: &Target, [frame, now]: [i32; 2], art: studio_model::Art, out: &mut Out) -> Result<Transaction, cmd::Refused> {
    let effect = target.effect(scene, frame).ok_or(cmd::Refused::NoBlock)?;
    let (layer, cel) = effect.layer.zip(effect.cel).ok_or(cmd::Refused::NotADrawing)?;
    let name = crate::graph::layer_name(scene);
    let (mut change, [added, node]) = cmd::draw_on_new_layer(scene, layer, frame, effect.id, &name, art.clone())?;
    let after = scene.with(&change);
    // What comes after the old drawing doesn't change the new one.
    let to = Target { id: node.clone(), layer: Some(added.clone()) };
    if let (Ok(from), Ok(route)) = (target.route(compiler, scene, now), to.route(compiler, &after, now)) {
        match compiler.carry(&from, &route, &art) {
            Some(moved) if moved != art => {
                let (cel, own) = (after.cel_at(&added, frame).ok_or(cmd::Refused::NoBlock)?, after.nodes[&node].own.as_deref());
                change = change.then(scene, |s| cmd::draw(s, cel, own, "", moved))?;
            }
            Some(_) => {}
            None => out.say = Some("The new drawing may show in another place, since an effect on the old layer can't be followed".into()),
        }
    }
    let held = scene.held(layer, frame).unwrap_or(frame..frame + 1);
    if (0..scene.info.length).any(|f| !held.contains(&f) && scene.cel_at(layer, f) == Some(cel)) {
        out.say = Some("The old drawing also shows on other frames. The strokes are gone there, and the new drawing isn't on them".into());
    }
    out.added = Some((added, after.nodes[&node].part()));
    Ok(change)
}

/// The changes to the timeline that a node wants, if any.
fn rest_of(scene: &Scene, target: &Target, frame: i32, changes: &NodeChanges) -> Result<Option<Transaction>, cmd::Refused> {
    let Some(effect) = target.effect(scene, frame) else { return Ok(None) };
    let layer = effect.layer;
    let block = layer.and_then(|l| scene.active_block(l, frame)).map(|a| a.block_id);
    let mut out: Option<Transaction> = None;
    let mut add = |f: &dyn Fn(&Scene) -> Result<Transaction, cmd::Refused>| {
        out = Some(match out.take() {
            Some(t) => t.then(scene, f)?,
            None => f(scene)?,
        });
        Ok(())
    };
    if !changes.pictures.is_empty() {
        add(&|s| match (layer, effect.cel, &changes.pictures[..]) {
            (Some(layer), ..) => cmd::place_pictures(s, layer, frame, &changes.pictures),
            // Without a block, it has one picture for every frame.
            (None, Some(cel), [one]) => cmd::edit_art(s, cel, "Load picture", |art| art.picture = Some(one.clone())),
            _ => Err(cmd::Refused::NotPlaced),
        })?;
    }
    if let Some((block, from)) = block.zip(changes.from) {
        add(&|s| cmd::set_from(s, block, from))?;
    }
    if let Some((block, length)) = block.zip(changes.length) {
        add(&|s| cmd::fit_block(s, block, length))?;
    }
    if let Some(name) = changes.name.as_ref().filter(|_| effect.node.name.is_none()) {
        add(&|s| cmd::rename(s, effect.id, name))?;
    }
    Ok(out)
}

/// Everything that a node wants to change, as one step.
pub fn changes_of(compiler: &Compiler, scene: &Scene, target: &Target, frame: i32, changes: NodeChanges) -> Result<Transaction, String> {
    let (mut out, mut now, label) = (Out::default(), scene.clone(), changes.label);
    let say = changes.say.clone();
    Controls::default().take(compiler, target, [frame, frame], &mut now, &mut None, changes, &Id::new("step"), &mut out);
    let all = out.changes.into_iter().collect::<Result<Vec<_>, _>>()?;
    let first = all.first().map(|t| t.label.clone());
    let edits: Vec<_> = all.into_iter().flat_map(|t| t.edits).collect();
    if edits.is_empty() {
        return Err(say.unwrap_or("Nothing was changed".into()));
    }
    Ok(Transaction::new(label.or(first.as_deref()).unwrap_or("Change effect"), edits))
}

/// A button with a node's icon.
pub fn tool_button(ui: &mut Ui, icon: &Icon, name: &str, on: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let color = crate::theme::paint_button(ui, rect, &response, on);
    paint_icon(ui.painter(), response.rect.center(), 0.75, icon, color);
    response
}

/// Draws an icon around a point.
pub fn paint_icon(painter: &Painter, middle: Pos2, scale: f32, icon: &Icon, color: Color32) {
    let corner = middle - Vec2::splat(12.0 * scale);
    let place = |points: &[[f32; 2]]| points.iter().map(|p| corner + Vec2::from(*p) * scale).collect::<Vec<_>>();
    for shape in icon.filled {
        painter.add(Shape::convex_polygon(place(shape), color, Stroke::NONE));
    }
    for line in icon.lines {
        painter.line(place(line), Stroke::new(1.4, color));
    }
}

/// What to say about a setting that is a list.
pub fn list_state(state: State) -> &'static str {
    match state {
        State::Still => "Not animated",
        State::Between => "Animated",
        State::Key(_) => "Keyframe here",
    }
}

/// The keyframe beside a setting. See [`key_clicks`].
fn key_button(ui: &mut Ui, state: State, name: &str) -> egui::Response {
    let (rect, key) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::click());
    key.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Keyframe for {name}")));
    paint_state(ui.painter(), rect.center(), 5.0, state, key.hovered());
    key.on_hover_text(state_hint(state))
}
