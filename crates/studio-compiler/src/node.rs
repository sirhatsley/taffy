//! The API that every node type uses, built in or not.

use crate::area::Area;
use crate::compile::CelShapes;
use crate::color::{ColorPicker, Swatches};
use crate::kernel::Kernel;
use crate::media::{Found, Media, MediaFile, MediaKind, Picture, Want};
use crate::shape::ShapeSet;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;
use studio_model::json::{Object, Value};
use studio_model::commands::NodeChange;
use studio_model::{Art, CORE, Catalog, Cel, Color, Effect, IMAGE, Id, Key, MATTE, NodeInfo, Record, Scene, Stroke, When, list_at, plugin_of, read_list, timing_at, value_at};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Makes an image without any input.
    Source,
    /// Changes its input one layer at a time, so depth is preserved. Only valid
    /// if changing layers separately gives the same result as changing them
    /// together, as with a transform.
    PerLayer,
    /// The same, but its input can be from another frame, which
    /// [`NodeType::input_frame`] says. The nodes before it notice nothing of this.
    Retime,
    /// Needs its whole input at once, and returns a single layer.
    Flatten,
    /// Puts its inputs on top of each other without changing them. They stay
    /// separate layers, unless the node has a parameter `flatten` that is true.
    /// The shader code isn't used.
    Composite,
    /// Makes no image. It only has outputs for other values, and needs no
    /// shader code.
    Value,
}

pub use studio_model::ValueType;

/// Where a peg shows, and how things there are turned and scaled compared with
/// its drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PegValue {
    pub at: [f32; 2],
    /// In degrees, clockwise on the screen.
    pub angle: f32,
    pub scale: f32,
}

/// A movement. It scales and turns around `pivot`, which then goes along.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transformation {
    pub moved: [f32; 2],
    /// In degrees, clockwise on the screen.
    pub angle: f32,
    pub scale: [f32; 2],
    pub pivot: [f32; 2],
}

impl Transformation {
    /// Does nothing.
    pub const NONE: Transformation = Transformation { moved: [0.0; 2], angle: 0.0, scale: [1.0; 2], pivot: [0.0; 2] };
}

/// The drawing that a timing has on a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub name: Arc<str>,
    /// The cel, if there is one yet. Drawings on different layers can have the same
    /// name.
    pub cel: Option<Id>,
}

/// A value on its way through the graph.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Number(f32),
    Point([f32; 2]),
    Color([f32; 4]),
    Peg(PegValue),
    Transformation(Transformation),
    Shapes(Arc<Vec<Stroke>>),
    /// The drawing to show.
    Timing(Shown),
    /// The frame of the last mark, or `Data::NO_MARK` before the first one.
    Marks(i32),
}

impl Data {
    pub const NO_MARK: Data = Data::Marks(i32::MIN);
    /// The value for an input of some type, if that can take it.
    pub fn to(self, kind: ValueType) -> Option<Data> {
        match (self, kind) {
            (Data::Peg(peg), ValueType::Point) => Some(Data::Point(peg.at)),
            (Data::Point(at), ValueType::Peg) => Some(Data::Peg(PegValue { at, angle: 0.0, scale: 1.0 })),
            // Another drawing counts like another mark. See `Eval::changes`.
            (data @ Data::Timing(_), ValueType::Marks) => Some(data),
            (data, kind) => (data.kind() == kind).then_some(data),
        }
    }
    pub fn kind(&self) -> ValueType {
        match self {
            Data::Number(_) => ValueType::Number,
            Data::Point(_) => ValueType::Point,
            Data::Color(_) => ValueType::Color,
            Data::Peg(_) => ValueType::Peg,
            Data::Shapes(_) => ValueType::Shapes,
            Data::Transformation(_) => ValueType::Transformation,
            Data::Timing(_) => ValueType::Timing,
            Data::Marks(_) => ValueType::Marks,
        }
    }
    pub(crate) fn is_valid(&self) -> bool {
        match self {
            Data::Number(n) => n.is_finite(),
            Data::Point(p) => p.iter().all(|n| n.is_finite()),
            Data::Color(c) => c.iter().all(|n| n.is_finite()),
            Data::Peg(p) => [p.at[0], p.at[1], p.angle, p.scale].iter().all(|n| n.is_finite()),
            Data::Transformation(t) => [t.moved, t.scale, t.pivot].iter().flatten().chain([&t.angle]).all(|n| n.is_finite()),
            Data::Shapes(_) | Data::Timing(_) | Data::Marks(_) => true,
        }
    }
}

/// An input or an output, besides the picture and the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Socket {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: ValueType,
}

impl Socket {
    pub const fn new(name: &'static str, label: &'static str, kind: ValueType) -> Socket {
        Socket { name, label, kind }
    }
}

/// The type of a value passed to a node's shader code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuType {
    Float,
    Vec2,
    Vec4,
    /// Pass to `shapes_color` in the shader.
    Shapes,
    /// A list of any length. Read it with `number_at` or `point_at`.
    Numbers,
    /// A picture from a file. Read it with `picture_at`.
    Picture,
}

#[derive(Clone, Debug)]
pub enum GpuValue {
    Float(f32),
    Vec2([f32; 2]),
    Vec4([f32; 4]),
    Shapes(Arc<ShapeSet>),
    Numbers(Arc<[f32]>),
    /// What `Eval::picture` returned.
    Picture(Picture),
}

impl GpuValue {
    pub fn kind(&self) -> GpuType {
        match self {
            GpuValue::Float(_) => GpuType::Float,
            GpuValue::Vec2(_) => GpuType::Vec2,
            GpuValue::Vec4(_) => GpuType::Vec4,
            GpuValue::Shapes(_) => GpuType::Shapes,
            GpuValue::Numbers(_) => GpuType::Numbers,
            GpuValue::Picture(_) => GpuType::Picture,
        }
    }
}

/// Where a point in a node's output comes from in its input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MapResult {
    /// Exactly one answer.
    Point([f32; 2]),
    /// Several answers. Nodes must not pick one of them.
    Ambiguous,
    /// No answer at this point.
    Outside,
    /// This node never maps points.
    Unsupported,
}

/// Something the user can change on a node. `Eval::number` and `Eval::switch`
/// read it. Numbers can be animated without the node doing anything for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    /// The key it is saved under.
    pub name: &'static str,
    /// What the user sees.
    pub label: &'static str,
    pub input: Input,
    /// What shows over the picture while the node is selected.
    pub control: Control,
    /// Whether it can have keyframes.
    pub animates: bool,
    /// What its keyframes are called, if they are markers. See [`Setting::marked`].
    pub marked: Option<Marks>,
    /// More about it, for the user. May be empty.
    pub hint: &'static str,
}

/// How the timeline shows a setting whose keyframes are markers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marks {
    /// The usual values and what they are called, which the menu offers.
    pub names: &'static [(f32, &'static str)],
    /// What other values are called, with `#` for the number.
    pub other: &'static str,
    /// Whether the number is a step in frames. The timeline shows where each one starts.
    pub steps: bool,
}

impl Marks {
    /// What a value is called.
    pub fn name(&self, value: f32) -> String {
        let found = self.names.iter().find(|(v, _)| *v == value).map(|n| n.1.to_string());
        found.unwrap_or_else(|| self.other.replace('#', &((value * 1000.0).round() / 1000.0).to_string()))
    }
}

/// How a setting is changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Number {
        default: f32,
        min: f32,
        max: f32,
        /// How much it changes for each point the pointer is dragged.
        speed: f32,
    },
    /// On or off.
    Switch { default: bool },
    /// One of several names. The name itself is saved.
    Choice { options: &'static [&'static str] },
    /// A color, from any color picker. The default is linear.
    Color { default: [f32; 4] },
    /// A peg of some layer. Its position is the one in the finished picture, or
    /// if the image input called `seen_from` is connected, the one there.
    Peg { seen_from: &'static str },
    /// A list of numbers that the node's tools change, such as the grid of a
    /// deformer. It has keyframes as a whole. `Eval::list` reads it.
    List,
    /// A layer with sounds. Its ID is saved.
    Sound,
    /// A color like `Color`, for what a tool starts with. Nothing can be connected
    /// to it, since tools don't follow the graph.
    Swatch { default: [f32; 4] },
    /// Ready-made values for one of the node's tools, such as a brush. The user's own
    /// ones for that tool are in the list too. [`read_preset`] reads it.
    Preset { tool: &'static str, presets: &'static [ToolPreset] },
}

/// The name and the values of what a setting made with [`Setting::preset`] has. One
/// that the user made is saved as a whole, so that a project has it wherever it is
/// opened. One that comes with the node is only a name.
pub fn read_preset(presets: &[ToolPreset], saved: &Value) -> Option<(String, Object)> {
    let Value::Object(fields) = saved else { return None };
    let name = find(fields, "name")?.as_str().ok()?.to_string();
    let values = match find(fields, "values") {
        Some(own) => own.clone().into_object().ok()?,
        None => presets.iter().find(|p| p.name == name)?.object(),
    };
    Some((name, values))
}

impl Input {
    /// What can be connected instead of typing a value. Every setting with a
    /// type is also an input with the same name.
    pub fn kind(&self) -> Option<ValueType> {
        match self {
            Input::Number { .. } => Some(ValueType::Number),
            Input::Color { .. } => Some(ValueType::Color),
            Input::Peg { .. } => Some(ValueType::Peg),
            Input::Switch { .. } | Input::Choice { .. } | Input::List | Input::Sound | Input::Swatch { .. } | Input::Preset { .. } => None,
        }
    }
}

/// A control for a setting, over the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// From the lowest to the highest value.
    Slider,
    /// The same, with more room for low values, such as for sizes.
    Logarithmic,
    /// A number to drag or type, or a box to check.
    Field,
    /// Only on the node itself.
    Hidden,
}

impl Setting {
    /// A number between two limits, such as an opacity.
    pub const fn slider(name: &'static str, label: &'static str, default: f32, min: f32, max: f32) -> Setting {
        let speed = (max - min) / 200.0;
        Setting { name, label, input: Input::Number { default, min, max, speed }, control: Control::Slider, animates: true, marked: None, hint: "" }
    }
    /// A number without real limits, such as a position.
    pub const fn number(name: &'static str, label: &'static str, default: f32, speed: f32) -> Setting {
        let input = Input::Number { default, min: -100_000.0, max: 100_000.0, speed };
        Setting { name, label, input, control: Control::Field, animates: true, marked: None, hint: "" }
    }
    pub const fn switch(name: &'static str, label: &'static str, default: bool) -> Setting {
        Setting { name, label, input: Input::Switch { default }, control: Control::Field, animates: false, marked: None, hint: "" }
    }
    /// A whole number that stays the same for the whole animation, such as a
    /// number of rows.
    pub const fn count(name: &'static str, label: &'static str, default: f32, min: f32, max: f32) -> Setting {
        let input = Input::Number { default, min, max, speed: 0.05 };
        Setting { name, label, input, control: Control::Field, animates: false, marked: None, hint: "" }
    }
    /// A size, on a slider with more room for small ones.
    pub const fn size(name: &'static str, label: &'static str, default: f32, min: f32, max: f32) -> Setting {
        Setting { control: Control::Logarithmic, ..Setting::slider(name, label, default, min, max) }
    }
    pub const fn choice(name: &'static str, label: &'static str, options: &'static [&'static str]) -> Setting {
        Setting { name, label, input: Input::Choice { options }, control: Control::Field, animates: false, marked: None, hint: "" }
    }
    pub const fn color(name: &'static str, label: &'static str, default: [f32; 4]) -> Setting {
        Setting { name, label, input: Input::Color { default }, control: Control::Field, animates: false, marked: None, hint: "" }
    }
    pub const fn peg(name: &'static str, label: &'static str) -> Setting {
        Setting { name, label, input: Input::Peg { seen_from: "" }, control: Control::Field, animates: false, marked: None, hint: "" }
    }
    /// Numbers that a tool changes, and that move together. See [`Input::List`].
    pub const fn list(name: &'static str, label: &'static str) -> Setting {
        Setting { name, label, input: Input::List, control: Control::Field, animates: true, marked: None, hint: "" }
    }
    pub const fn sound(name: &'static str, label: &'static str) -> Setting {
        Setting { name, label, input: Input::Sound, control: Control::Field, animates: false, marked: None, hint: "" }
    }
    /// A color that a tool starts with. See [`Input::Swatch`].
    pub const fn swatch(name: &'static str, label: &'static str, default: [f32; 4]) -> Setting {
        Setting { name, label, input: Input::Swatch { default }, control: Control::Field, animates: false, marked: None, hint: "" }
    }
    /// What else a tool starts with, such as a brush. See [`Input::Preset`].
    pub const fn preset(name: &'static str, label: &'static str, tool: &'static str, presets: &'static [ToolPreset]) -> Setting {
        Setting { name, label, input: Input::Preset { tool, presets }, control: Control::Field, animates: false, marked: None, hint: "" }
    }
    /// For a peg: takes its position from an image input with this name, if
    /// something is connected to it.
    pub const fn seen_from(self, input: &'static str) -> Setting {
        Setting { input: Input::Peg { seen_from: input }, ..self }
    }
    pub const fn hint(self, hint: &'static str) -> Setting {
        Setting { hint, ..self }
    }
    /// A number whose keyframes are markers: each one lasts until the next, and the
    /// timeline shows that as a stretch. Before the first marker, it is the value
    /// that the setting has without any.
    pub const fn marked(self, marks: Marks) -> Setting {
        Setting { animates: true, marked: Some(marks), ..self }
    }
    /// The same setting without a control over the picture.
    pub const fn hidden(self) -> Setting {
        Setting { control: Control::Hidden, ..self }
    }
}

/// What a node draws over the picture while it is selected. Positions are in its
/// output. Lines and handles keep their thickness at any zoom.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    pub lines: Vec<Line>,
    pub handles: Vec<Handle>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub points: Vec<[f32; 2]>,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// The thing being edited.
    Main,
    /// Less important, such as the inside of a grid.
    Thin,
    /// For comparison, such as where something started.
    Dashed,
    /// A line that only helps with drawing, and was made by the program.
    Guide,
    /// The same, made by the user.
    Drawn,
    /// Something that will be closed or joined.
    Closed,
}

/// Something to drag in the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Handle {
    /// Any number that tells the node which one it is.
    pub id: usize,
    pub at: [f32; 2],
    /// Draws a line to the handle from here.
    pub from: Option<[f32; 2]>,
    pub look: Look,
    /// What it does, for the user.
    pub label: Cow<'static, str>,
    /// A name that always shows beside it. May be empty.
    pub name: String,
}

impl Handle {
    pub fn new(id: usize, at: [f32; 2], look: Look, label: impl Into<Cow<'static, str>>) -> Handle {
        Handle { id, at, from: None, look, label: label.into(), name: String::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Move,
    Turn,
    Resize,
    Point,
    /// A smaller point, for the direction of a curve.
    Direction,
    /// A peg on a drawing.
    Peg,
}

/// A handle that is being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    /// The ID of the handle.
    pub handle: usize,
    pub to: [f32; 2],
    /// Whether these keys are held.
    pub shift: bool,
    pub ctrl: bool,
}

/// A tool that a node type brings along. It shows as a button while the node is
/// selected. While it is used, `Eval::tool` has its name, the pen and the mouse
/// go to the node, and handles still work. What the pen does goes to
/// `NodeType::gesture` if the node returns one, and else to `NodeType::pointer`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tool {
    pub name: &'static str,
    pub label: &'static str,
    /// What to do, shown while it is used.
    pub hint: &'static str,
    pub icon: Icon,
    /// A letter that picks the tool.
    pub key: Option<char>,
    /// What the user can set for the tool. `Eval::tool_number` and
    /// `Eval::tool_color` read these. They belong to the user, not to the scene,
    /// and tools of one node type share the ones with the same name.
    pub settings: &'static [Setting],
    /// More of them, for a tool with too many to show beside it. They show in the
    /// Brushes panel, under headings.
    pub more: &'static [Section],
    /// Settings that a preset leaves alone unless it has a value for them, since
    /// they belong to the hand and not to the brush.
    pub keeps: &'static [&'static str],
    /// The setting that has the size of the pointer, if any.
    pub size: Option<&'static str>,
    /// Whether using it on an empty or held frame can start a new drawing, if
    /// the user has turned that on.
    pub draws: bool,
    /// Whether it stays picked when another node of this type is selected. A
    /// tool that sets something up shouldn't.
    pub stays: bool,
    /// Whether its letter goes back to the tool before when it is already used, so
    /// that one button of a pen can switch between a brush and an eraser.
    pub returns: bool,
}

/// What the [ and ] keys ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resize {
    /// [
    Smaller,
    /// ]
    Larger,
}

impl Resize {
    /// The next size: about 15% more or less, in whole numbers from 10 on and in
    /// halves below, within the limits.
    pub fn apply(self, size: f32, min: f32, max: f32) -> f32 {
        let new = match self {
            Resize::Smaller => (size / 1.15).min(size - 0.5),
            Resize::Larger => (size * 1.15).max(size + 0.5),
        };
        let step = if new >= 10.0 { 1.0 } else { 0.5 };
        ((new / step).round() * step).clamp(min, max)
    }
}

impl Tool {
    pub const fn new(name: &'static str, label: &'static str, hint: &'static str, icon: Icon) -> Tool {
        Tool { name, label, hint, icon, key: None, settings: &[], more: &[], keeps: &[], size: None, draws: false, stays: false, returns: false }
    }
}

/// Settings of a tool that belong together.
#[derive(Clone, Copy, Debug)]
pub struct Section {
    pub label: &'static str,
    pub settings: &'static [Setting],
    /// Whether these do anything, given the other settings of the tool.
    pub matters: fn(&Object) -> bool,
}

impl PartialEq for Section {
    fn eq(&self, other: &Section) -> bool {
        (self.label, self.settings) == (other.label, other.settings)
    }
}

impl Section {
    pub const fn new(label: &'static str, settings: &'static [Setting]) -> Section {
        Section { label, settings, matters: |_| true }
    }
}

/// Values for the settings of a tool under a name, such as a brush. The user can
/// save more of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolPreset {
    pub name: &'static str,
    /// The heading it is under.
    pub group: &'static str,
    /// What it is good for, for the user.
    pub hint: &'static str,
    /// The tool that it is for.
    pub tool: &'static str,
    /// The settings that aren't the default. Colors stay as they are.
    pub values: &'static [(&'static str, Given)],
}

impl ToolPreset {
    /// The values as they are saved.
    pub fn object(&self) -> Object {
        self.values.iter().map(|(name, v)| (name.to_string(), v.value())).collect()
    }
}

/// A value in a [`ToolPreset`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Given {
    Number(f32),
    Switch(bool),
    Choice(&'static str),
}

impl Given {
    pub fn value(self) -> Value {
        match self {
            Given::Number(n) => Value::float(n),
            Given::Switch(on) => Value::Bool(on),
            Given::Choice(name) => Value::text(name),
        }
    }
}

impl Setting {
    /// What it starts with, as it is saved. `None` for something without a
    /// default of its own, such as a peg or a color.
    pub fn default_value(&self) -> Option<Value> {
        match self.input {
            Input::Number { default, .. } => Some(Value::float(default)),
            Input::Switch { default } => Some(Value::Bool(default)),
            Input::Choice { options } => options.first().map(|o| Value::text(*o)),
            Input::Color { .. } | Input::Swatch { .. } | Input::Preset { .. } | Input::Peg { .. } | Input::List | Input::Sound => None,
        }
    }
}

impl Tool {
    /// All settings, beside it and under headings.
    pub fn all_settings(&self) -> impl Iterator<Item = &'static Setting> {
        self.settings.iter().chain(self.more.iter().flat_map(|s| s.settings))
    }
    /// Turns the values of a tool into those of a preset. What the preset doesn't
    /// have goes back to its default, except for colors.
    pub fn apply(&self, given: &Object, values: &mut Object) {
        for setting in self.all_settings() {
            let Some(default) = setting.default_value() else { continue };
            let given = find(given, setting.name).cloned();
            if given.is_none() && self.keeps.contains(&setting.name) {
                continue;
            }
            let new = given.unwrap_or(default);
            match values.iter_mut().find(|(key, _)| key == setting.name) {
                Some(old) => old.1 = new,
                None => values.push((setting.name.into(), new)),
            }
        }
    }
}

/// A small picture made of lines, in a square from 0 to 24. The program draws it
/// in the colors of its interface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Icon {
    pub lines: &'static [&'static [[f32; 2]]],
    /// Closed shapes without holes or dents.
    pub filled: &'static [&'static [[f32; 2]]],
}

/// Something that a node shows beside its tools, for things that aren't
/// settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// Tells the node which one it is.
    pub id: String,
    pub label: String,
    pub hint: String,
    pub kind: FieldKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    /// With `warn`, it is highlighted because something is out of date.
    Button { enabled: bool, warn: bool },
    /// Text to edit.
    Text { value: String },
    /// A whole number to change.
    Number { value: f32, min: f32, max: f32 },
    /// Only the label, to tell the user something.
    Note,
}

/// What the user did with a field.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldInput {
    Pressed,
    Text(String),
    Number(f32),
}

/// Something the user did with a node's tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    pub action: Action,
    /// The position in the node's output.
    pub at: [f32; 2],
    /// How hard the pen presses, from 0 to 1. A mouse has none, and neither
    /// does a pen that doesn't touch.
    pub pressure: Option<f32>,
    pub shift: bool,
    pub ctrl: bool,
}

/// The use of a tool from a press to a release, for tools that only change
/// something at the end. The node makes one for each press.
pub trait Gesture {
    /// The pen went somewhere. This gets every position that the pen reports,
    /// starting with the press.
    fn pen(&mut self, eval: &Eval, pointer: &Pointer);
    /// The pen is where the node's output doesn't show. Return false to end the
    /// gesture here, as if the pen was lifted.
    fn outside(&mut self) -> bool {
        true
    }
    /// What to show until the end. The program asks once for each redraw.
    fn preview(&mut self, _eval: &Eval) -> Preview {
        Preview::default()
    }
    fn finish(self: Box<Self>, eval: &Eval) -> Changes;
}

/// Something that isn't part of the scene yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    /// Shows in front of the drawing's strokes. This is quicker than `art`.
    pub stroke: Option<Stroke>,
    /// Shows instead of the drawing, until the next one.
    pub art: Option<Art>,
    /// Shows over the picture, in the node's output.
    pub lines: Vec<Line>,
    /// Changes the node until the next one, such as the grid of a deformer.
    pub change: Option<NodeChange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Press,
    /// A second press, soon after the first and in the same place.
    DoublePress,
    Drag,
    Release,
    /// The Enter key.
    Accept,
    /// The Escape key.
    Cancel,
}

/// What a tool or a handle does to its node. Everything from pressing the
/// button to releasing it is undone as one step.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    pub change: NodeChange,
    /// Switches to another tool of the node, or to none.
    pub tool: Option<Option<&'static str>>,
    /// New values for settings of the node's tools, such as a color that was
    /// picked up from the drawing.
    pub settings: Object,
    /// Replaces what is on the drawing. Only for nodes that show one.
    pub art: Option<Art>,
    /// Puts this on a new drawing on a layer of its own, just in front of this one.
    /// It shows on the same frames as the drawing that is there now, in a node of
    /// the same type, and is selected.
    pub new_layer: Option<Art>,
    /// Gives a peg another name, on all drawings of the layer and in the nodes
    /// that follow it.
    pub rename_peg: Option<(String, String)>,
    /// What this is called in the undo menu.
    pub label: Option<&'static str>,
    /// Something to tell the user, such as why nothing happened.
    pub say: Option<String>,
    /// Pictures from files, for the drawing that shows on this frame and the ones on
    /// the frames after it. One that was only held gets a drawing of its own.
    pub pictures: Vec<String>,
    /// Makes the block this long, or as long as there is room for.
    pub length: Option<i32>,
    /// How many frames of its files the block skips.
    pub from: Option<i32>,
    /// Names the node, if nobody has.
    pub name: Option<String>,
    /// Something that takes a while, for the program to do in the background.
    /// `NodeType::done` gets the result.
    pub job: Option<Job>,
}

/// Work that a node can ask the program for.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// Find the mouths for what is said on a layer with sounds.
    Mouths {
        layer: Id,
        /// What is said, or nothing if that isn't known.
        words: String,
        /// Whether it is in English.
        english: bool,
        /// Whether to use the mouths G, H and X too.
        extra: bool,
    },
    /// Ask the user for files, and copy them into the project unless the user
    /// wants something else.
    Files {
        /// Comes back with the result.
        id: &'static str,
        kind: MediaKind,
        /// Whether to ask for a folder instead.
        folder: bool,
        /// Whether the user can pick more than one.
        several: bool,
        /// Doesn't ask, and copies these files into the project.
        keep: Vec<String>,
    },
}

/// What came of a [`Job`].
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    /// When each mouth starts, in seconds from the start of the scene, and its
    /// name. `rate` is how many frames there are in a second.
    Mouths { mouths: Vec<(f32, String)>, rate: f32 },
    /// The files that the user picked, for the job with this ID.
    Files { id: String, files: Vec<MediaFile> },
}

impl Changes {
    pub fn none() -> Changes {
        Changes::default()
    }
    /// Changes numbers. Animated ones get a keyframe on this frame.
    pub fn numbers<N: Into<String>>(numbers: impl IntoIterator<Item = (N, f32)>) -> Changes {
        let numbers = numbers.into_iter().map(|(name, n)| (name.into(), n)).collect();
        Changes { change: NodeChange { numbers, ..Default::default() }, ..Changes::default() }
    }
    /// Changes a setting made with [`Setting::list`].
    pub fn list(name: &str, list: Arc<[f32]>) -> Changes {
        Changes { change: NodeChange { lists: vec![(name.into(), list)], ..Default::default() }, ..Changes::default() }
    }
    /// Saves other data on the node. `Eval::value` reads it.
    pub fn save(mut self, name: &str, value: Value) -> Changes {
        self.change.data.push((name.into(), Some(value)));
        self
    }
    pub fn remove(mut self, name: &str) -> Changes {
        self.change.data.push((name.into(), None));
        self
    }
    /// Puts numbers back to their defaults, and removes their keyframes.
    pub fn reset(mut self, names: impl IntoIterator<Item = String>) -> Changes {
        self.change.reset.extend(names);
        self
    }
    pub fn switch_to(mut self, tool: Option<&'static str>) -> Changes {
        self.tool = Some(tool);
        self
    }
    /// Changes what is on the drawing.
    pub fn draw(label: &'static str, art: Art) -> Changes {
        Changes { art: Some(art), label: Some(label), ..Changes::default() }
    }
    pub fn say(text: impl Into<String>) -> Changes {
        Changes { say: Some(text.into()), ..Changes::default() }
    }
    pub(crate) fn is_valid(&self) -> bool {
        self.change.numbers.iter().all(|(_, n)| n.is_finite()) && self.change.lists.iter().all(|(_, l)| l.iter().all(|n| n.is_finite()))
    }
}

/// Something that the user can show or hide for every node that has it, in the
/// View menu. Types of nodes with the same name share it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewOption {
    /// The key it is saved under, such as `acme.guides`.
    pub name: &'static str,
    /// What the user sees, such as "Guides".
    pub label: &'static str,
    pub hint: &'static str,
    pub default: bool,
}

pub trait NodeType: Send + Sync {
    /// A permanent name such as `acme.swirl`.
    fn id(&self) -> &str;
    fn version(&self) -> u32 {
        1
    }
    fn role(&self) -> Role;

    /// What the user sees. Defaults to the last part of the ID.
    fn label(&self) -> &str {
        self.id().rsplit('.').next().unwrap_or(self.id())
    }
    /// What a node with these settings goes by until the user names it, if a setting
    /// makes it something else than its type says.
    fn title(&self, _params: &Object) -> &str {
        self.label()
    }
    /// The heading that the node is under where the user can add one, such as
    /// "Deform". Any name will do, and nodes with the same one come together.
    fn group(&self) -> &str {
        "Other"
    }
    /// What it does, in a sentence, for the list of nodes. May be empty.
    fn about(&self) -> &str {
        crate::about::about(self.id())
    }
    /// Whether it shows something from drawings, as Brush and Fill do. In a drawing,
    /// it shows on the same frames as the strokes, and elsewhere on those of the
    /// Brush it gets its timing from. `Eval::art` has what is on the drawing.
    fn in_drawing(&self) -> bool {
        false
    }
    /// Whether it shows the strokes that are connected to it in its own way. The
    /// node they come from then leaves that to this one, except for a stroke that
    /// is still being drawn.
    fn shows_strokes(&self) -> bool {
        false
    }
    /// Whether its fields ask the user for files. The program then shows the choice
    /// to refer to them instead of copying them.
    fn imports(&self) -> bool {
        false
    }
    /// Whether it only shows in the editor, like a sketch. It is left out of
    /// finished pictures: a source shows nothing there, and an effect does
    /// nothing. `params` has the settings of the node.
    fn editor_only(&self, _params: &Object) -> bool {
        false
    }
    /// What the user can show or hide in the View menu. `Eval::shows` has the
    /// value. Finished pictures always use the default.
    fn view_options(&self) -> &[ViewOption] {
        &[]
    }
    /// More inputs, besides the image and the settings. A picture called `matte`
    /// is a second one that the shader can read with `matte_image(point, ctx)`.
    /// It is one layer, and empty if nothing is connected. What is connected there
    /// no longer shows by itself.
    fn inputs(&self) -> &[Socket] {
        &[]
    }
    /// More outputs, besides the image.
    fn outputs(&self) -> &[Socket] {
        &[]
    }
    /// The value of one of `outputs` on this frame, or `None` if there is none.
    fn output(&self, _eval: &Eval, _name: &str) -> Option<Data> {
        None
    }

    /// The settings to show on the node, in order. Those with a control also show
    /// over the picture, and any number can have keyframes.
    fn settings(&self) -> &[Setting] {
        &[]
    }

    /// Values for a new node, if the defaults don't suit the size of the page or
    /// the frame that it is added on. The first frame of the scene is 0.
    fn starting(&self, _page: [f32; 2], _frame: i32) -> Vec<(&'static str, f32)> {
        vec![]
    }

    /// More numbers that can have keyframes, with their defaults, for a node that
    /// has as many as the user makes, such as the points of a curve.
    fn more_numbers(&self, _eval: &Eval) -> Vec<(String, f32)> {
        vec![]
    }

    /// Lines and handles to show in the picture while the node is selected.
    /// `Eval::unit` helps to give things the same size at any zoom.
    fn overlay(&self, _eval: &Eval) -> Overlay {
        Overlay::default()
    }
    /// What dragging a handle does.
    fn drag(&self, _eval: &Eval, _drag: &Drag) -> Changes {
        Changes::none()
    }

    /// The node's own tools.
    fn tools(&self) -> &[Tool] {
        &[]
    }
    /// The tool to start with, if the node can't do anything before it is used.
    fn first_tool(&self, _eval: &Eval) -> Option<&'static str> {
        None
    }
    /// The letter of a tool on a node with these settings. When a drawing has several
    /// nodes of a type, this lets each of them have a letter of its own.
    fn tool_key(&self, _params: &Object, tool: &Tool) -> Option<char> {
        tool.key
    }
    /// What a tool's settings start with in a project, if the defaults don't
    /// suit its colors, or if the node says something about that in `params`.
    fn tool_starting(&self, _colors: &Swatches, _params: &Object) -> Object {
        vec![]
    }
    /// The settings that `tool_starting` goes by. Nodes with the same values for them
    /// share the settings of their tools, and others have their own. Changing one on
    /// the node starts the tools again with what it says now.
    fn tool_defaults(&self) -> &[&str] {
        &[]
    }
    /// Ready-made settings for the tools, such as brushes. The Brushes panel shows
    /// them.
    fn presets(&self) -> &[ToolPreset] {
        &[]
    }
    /// A picture of what a tool does with some settings, for the Brushes panel. It
    /// has colors that aren't multiplied by alpha, for a screen. `ink` is the
    /// color to use.
    fn sample(&self, _tool: &str, _values: &Object, _ink: [u8; 3], _size: [usize; 2]) -> Option<Vec<[u8; 4]>> {
        None
    }
    /// The user pressed [ or ]. Returns new values for settings of the tools, by
    /// name. `tool` is the one that is used, and `values` has what was changed
    /// from the defaults. Every key press comes here, whatever the tool is. If
    /// nothing is returned, the Brush node gets it instead.
    ///
    /// Without this, it changes the `size` of the tool, or of the node's first
    /// tool that has one.
    fn resize(&self, tool: Option<&str>, values: &Object, to: Resize) -> Object {
        let tools = self.tools();
        let own = tools.iter().find(|t| Some(t.name) == tool && t.size.is_some());
        let size = own.or(tools.iter().find(|t| t.size.is_some())).and_then(|t| t.settings.iter().find(|s| Some(s.name) == t.size));
        let Some(Setting { name, input: Input::Number { default, min, max, .. }, .. }) = size else { return vec![] };
        let now = find(values, name).and_then(|v| v.as_float().ok()).unwrap_or(*default);
        vec![(name.to_string(), Value::float(to.apply(now, *min, *max)))]
    }
    /// More to show beside the tools. This can depend on `Eval::tool`.
    fn fields(&self, _eval: &Eval) -> Vec<Field> {
        vec![]
    }
    /// What the user did with a field.
    fn field(&self, _eval: &Eval, _id: &str, _input: &FieldInput) -> Changes {
        Changes::none()
    }

    /// What came of the job in `Changes::job`.
    fn done(&self, _eval: &Eval, _done: &Done) -> Changes {
        Changes::none()
    }

    /// Starts a gesture with the tool in `Eval::tool`. `None` sends the pen to
    /// `pointer` instead.
    fn gesture(&self, _eval: &Eval) -> Option<Box<dyn Gesture>> {
        None
    }
    /// What the pen or mouse does with the tool in `Eval::tool`.
    fn pointer(&self, _eval: &Eval, _pointer: &Pointer) -> Changes {
        Changes::none()
    }

    /// What the Copy command takes. `None` if there is nothing.
    fn copy(&self, _eval: &Eval) -> Option<Value> {
        None
    }
    /// Adds something that `copy` returned, maybe that of another node type.
    fn paste(&self, _eval: &Eval, _copied: &Value) -> Changes {
        Changes::say("This node can't take what was copied")
    }
    /// Removes what `copy` takes.
    fn clear(&self, _eval: &Eval) -> Changes {
        Changes::none()
    }

    /// Markers that a new node gets on the frame where it is added: settings made with
    /// [`Setting::marked`], and their values.
    fn starting_markers(&self) -> &[(&str, f32)] {
        &[]
    }

    /// For [`Role::Retime`]: the frame of the scene that its input is from, such as an
    /// earlier one to hold it. Everything before the node is worked out as if it were
    /// that frame, and tools that work there change what that frame has.
    fn input_frame(&self, eval: &Eval) -> i32 {
        eval.frame
    }

    /// The values `evaluate` returns, which the shader reads as `params.<name>`.
    fn params(&self) -> &[(&str, GpuType)] {
        &[]
    }

    /// Runs on the CPU for each frame. Must return the values listed in `params`.
    fn evaluate(&self, _eval: &Eval) -> Vec<GpuValue> {
        vec![]
    }

    /// The area the shader can draw in, from the values `evaluate` returned and
    /// the area of its input, which is empty for a source. Anything drawn
    /// outside may be cut off. Nodes that don't say are never skipped, which is
    /// correct but slower.
    fn area(&self, _values: &[GpuValue], _input: Area) -> Area {
        Area::EVERYWHERE
    }

    /// Finds the input point that is shown at an output point, so tools can
    /// work through the node. `values` are the ones `evaluate` returned.
    fn to_input(&self, _values: &[GpuValue], _point: [f32; 2]) -> MapResult {
        MapResult::Unsupported
    }

    /// Finds the output point that shows an input point, to draw handles and
    /// guides in the right place.
    fn to_output(&self, _values: &[GpuValue], _point: [f32; 2]) -> MapResult {
        MapResult::Unsupported
    }

    /// WGSL that defines `fn sample(p: vec2f, ctx: Ctx) -> vec4f` and returns
    /// premultiplied linear color. It can use `params`, `ctx`, `shapes_color`,
    /// `number_at(list, i)`, `point_at(list, i)`, `picture_at(picture, pixel, blend)`,
    /// `random(ctx, n)` and, unless the
    /// node is a source, `input_image(point, ctx)`. There are also
    /// `to_display(color)` and `from_display(color)` between linear light and what
    /// a screen gets, `luminance(color)`, and `noise_at(point, seed)`, which is
    /// smooth and goes from 0 to 1. Only nodes that make no image can leave the
    /// code out.
    fn kernel(&self) -> &str {
        ""
    }
}

/// Finds what is connected to an input on a frame of the scene, or the peg that
/// was picked for it.
pub(crate) type Ask<'a> = &'a dyn Fn(&str, i32) -> Option<Data>;

/// What a node can see while it is evaluated.
#[derive(Clone, Copy)]
pub struct Eval<'a> {
    pub params: &'a Object,
    /// Frames since the start of the block.
    pub time: f32,
    /// The frame of the scene, starting with 0.
    pub frame: i32,
    /// How many frames of its files the block skips. Below 0, they start later.
    pub from: i32,
    /// The size of the page.
    pub page: [f32; 2],
    /// Frames per second in the project, as a fraction.
    pub rate: [u32; 2],
    /// For handles: about the size of a point on the screen, in the picture.
    pub unit: f32,
    /// For tools: how much larger things are in the node's output than in the
    /// picture, where the pen went down.
    pub scale: f32,
    /// For tools: the size of a pixel on the screen, in the picture.
    pub pixel: f32,
    /// The node's tool that is being used, if any. `evaluate` can use this too,
    /// for example to show the drawing without the effect while it is set up.
    pub tool: Option<&'a str>,
    /// For `overlay`: where the pointer is, in the node's output.
    pub pointer: Option<[f32; 2]>,
    pub(crate) shapes: &'a CelShapes,
    pub(crate) keys: &'a BTreeMap<String, Vec<Key>>,
    pub(crate) settings: &'a [Setting],
    /// The length of the content, if it repeats.
    pub(crate) looped: Option<i32>,
    pub(crate) cel: Option<&'a Arc<Cel>>,
    pub(crate) cel_id: Option<&'a Id>,
    /// Which art of the cel is the node's own, and which that of its Brush node.
    pub(crate) own: Option<&'a str>,
    pub(crate) brush: Option<&'a str>,
    pub(crate) tool_values: &'a Object,
    pub(crate) colors: Option<Swatches<'a>>,
    /// Inputs that have something to ask for.
    pub(crate) wired: &'a [&'a str],
    pub(crate) ask: Option<Ask<'a>>,
    pub(crate) pegs: &'a [String],
    pub(crate) view: Option<&'a BTreeMap<String, bool>>,
    pub(crate) scene: Option<&'a Scene>,
    pub(crate) media: Option<&'a dyn Media>,
}

fn find<'a>(values: &'a Object, name: &str) -> Option<&'a Value> {
    values.iter().find(|(key, _)| key == name).map(|(_, v)| v)
}

impl<'a> Eval<'a> {
    /// Something saved on the node.
    pub fn value(&self, name: &str) -> Option<&'a Value> {
        find(self.params, name)
    }
    /// What is connected to an input, or the peg picked for a setting.
    pub fn input(&self, name: &str) -> Option<Data> {
        self.input_on(name, self.frame)
    }
    /// The same on any frame of the scene, for nodes that depend on what
    /// happened before, such as a spring.
    pub fn input_on(&self, name: &str, frame: i32) -> Option<Data> {
        // Most inputs have nothing, so this is quick.
        self.ask.filter(|_| self.wired.contains(&name)).and_then(|ask| ask(name, frame))
    }
    /// Finds a picture or a frame of a video. While it is being read, there may be
    /// none yet, and then `evaluate` runs again later. For a file that isn't there,
    /// this has a picture that says so.
    pub fn picture(&self, want: &Want) -> Picture {
        match self.media.map(|m| m.picture(want)) {
            None => Picture::default(),
            Some(Found::Ready(image)) => Picture { image: Some(image), problem: None },
            Some(Found::Waiting(image)) => Picture { image, problem: None },
            Some(Found::Missing(problem)) => Picture { image: Some(crate::media::not_found().clone()), problem: Some(problem) },
        }
    }
    /// The sounds of the layer picked for a setting, as text that changes when
    /// they do. `None` without a layer, or if it has no sounds.
    pub fn sounds(&self, name: &str) -> Option<String> {
        let (scene, layer) = (self.scene?, self.value(name)?.as_id().ok()?);
        let sounds = &scene.layers.get(&layer)?.sounds;
        let one = |s: &studio_model::Sound| format!("{}@{}+{}:{}", s.file, s.start, s.from, s.length);
        (!sounds.is_empty()).then(|| format!("{layer} {}", sounds.iter().map(one).collect::<Vec<_>>().join(" ")))
    }
    /// The drawing that this node picks for this frame, from the `timing` that it
    /// saved.
    pub fn timing(&self) -> Option<&'a str> {
        timing_at(self.params, self.frame)
    }
    /// Whether something is connected to an input.
    pub fn is_connected(&self, name: &str) -> bool {
        self.wired.contains(&name)
    }
    /// A number: from a wire if there is one, or else its keyframes, or else the
    /// value of the setting. The default is for when there is none of these.
    pub fn number(&self, name: &str, default: f32) -> f32 {
        self.number_on(name, default, self.frame)
    }
    /// The same on another frame of the scene.
    pub fn number_on(&self, name: &str, default: f32, frame: i32) -> f32 {
        if let Some(Data::Number(n)) = self.input_on(name, frame) {
            return n;
        }
        let time = self.time + (i64::from(frame) - i64::from(self.frame)) as f32;
        if self.settings.iter().any(|s| s.marked.is_some() && s.name == name) && self.keys.get(name).is_some_and(|k| !k.is_empty()) {
            if let Some(marker) = self.marker(name, time) {
                return marker.value;
            }
            return self.value(name).and_then(|v| v.as_float().ok()).unwrap_or(default);
        }
        if let Some(value) = self.keys.get(name).and_then(|keys| value_at(keys, When { time, now: frame as f32, looped: self.looped })) {
            return value;
        }
        self.value(name).and_then(|v| v.as_float().ok()).unwrap_or(default)
    }
    /// A setting made with [`Setting::list`], with its keyframes. Empty if the
    /// tools haven't changed it.
    pub fn list(&self, name: &str) -> Arc<[f32]> {
        let animated = self.keys.get(name).and_then(|keys| list_at(keys, self.time, self.looped));
        animated.or_else(|| read_list(self.value(name)?).ok()).unwrap_or_default()
    }
    pub fn switch(&self, name: &str, default: bool) -> bool {
        self.value(name).and_then(|v| v.as_bool().ok()).unwrap_or(default)
    }
    /// Which of the options is chosen. The first one is the default.
    pub fn choice(&self, name: &str, options: &[&str]) -> usize {
        let saved = self.value(name).and_then(|v| v.as_str().ok());
        options.iter().position(|o| Some(*o) == saved).unwrap_or(0)
    }
    /// A point from a wire.
    pub fn point(&self, name: &str) -> Option<[f32; 2]> {
        match self.input(name)?.to(ValueType::Point)? {
            Data::Point(p) => Some(p),
            _ => None,
        }
    }
    /// A peg, from a wire or picked by the user.
    pub fn peg(&self, name: &str) -> Option<PegValue> {
        self.peg_on(name, self.frame)
    }
    pub fn peg_on(&self, name: &str, frame: i32) -> Option<PegValue> {
        match self.input_on(name, frame)?.to(ValueType::Peg)? {
            Data::Peg(p) => Some(p),
            _ => None,
        }
    }
    pub fn transformation_on(&self, name: &str, frame: i32) -> Option<Transformation> {
        match self.input_on(name, frame)? {
            Data::Transformation(t) => Some(t),
            _ => None,
        }
    }
    /// The frames after `after`, up to `until`, where an input for marks or a timing
    /// has something new: a mark, or another drawing. Frames without a drawing don't
    /// count, and neither does the first drawing, which nothing was there before.
    pub fn changes(&self, name: &str, after: i32, until: i32) -> Vec<i32> {
        if !self.is_connected(name) || after >= until {
            return vec![];
        }
        let mut last = None;
        // What came before says what is new. Nothing starts before the scene does.
        let mut out = vec![];
        for frame in after.min(0)..=until {
            let Some(now) = self.input_on(name, frame) else { continue };
            // A mark on the first frame is one, although nothing was there before.
            let new = last.as_ref().map_or(matches!(now, Data::Marks(_)) && now != Data::NO_MARK, |last| *last != now);
            if new && frame > after {
                out.push(frame);
            }
            last = Some(now);
        }
        out
    }
    /// The frame of the scene with the last keyframe of a setting, up to this one.
    pub fn last_key(&self, name: &str) -> Option<i32> {
        let (keys, time) = (self.keys.get(name)?, self.time.floor() as i32);
        let before = keys.iter().rev().find(|k| k.frame <= time).map(|k| k.frame);
        // In content that repeats, that can be in the round before.
        let local = before.or_else(|| Some(keys.last()?.frame.saturating_sub(self.looped?)))?;
        Some(self.frame.saturating_sub(time.saturating_sub(local)))
    }
    /// The marker that counts at a time. Each round of content that repeats is by
    /// itself.
    fn marker(&self, name: &str, time: f32) -> Option<&'a Key> {
        self.keys.get(name)?.iter().rev().find(|k| k.frame as f32 <= time)
    }
    /// The frame of the scene since when a setting made with [`Setting::marked`] has
    /// what it has now: that of its marker, or else where its content starts.
    pub fn marked_since(&self, name: &str) -> i32 {
        let since = self.marker(name, self.time).map_or(0, |k| k.frame);
        self.frame.saturating_sub((self.time.floor() as i32).saturating_sub(since))
    }
    /// How many keyframes a setting has.
    pub fn key_count(&self, name: &str) -> usize {
        self.keys.get(name).map_or(0, Vec::len)
    }
    /// A color as linear RGBA, not multiplied by alpha.
    pub fn color(&self, name: &str, default: [f32; 4]) -> [f32; 4] {
        if let Some(Data::Color(c)) = self.input(name) {
            return c;
        }
        let Some(color) = self.value(name).and_then(|v| Color::read(v.clone()).ok()) else { return default };
        self.colors.map_or(default, |c| c.resolve(&color).unwrap_or(crate::color::MISSING))
    }

    /// One of the settings of the tool that is being used.
    pub fn tool_number(&self, name: &str, default: f32) -> f32 {
        find(self.tool_values, name).and_then(|v| v.as_float().ok()).unwrap_or(default)
    }
    pub fn tool_switch(&self, name: &str, default: bool) -> bool {
        find(self.tool_values, name).and_then(|v| v.as_bool().ok()).unwrap_or(default)
    }
    /// Which of the options is chosen. The first one is the default.
    pub fn tool_choice(&self, name: &str, options: &[&str]) -> usize {
        let saved = find(self.tool_values, name).and_then(|v| v.as_str().ok());
        options.iter().position(|o| Some(*o) == saved).unwrap_or(0)
    }
    /// All of them, as far as they were changed.
    pub fn tool_values(&self) -> &'a Object {
        self.tool_values
    }
    /// The size of a pixel on the screen, in the node's output.
    pub fn screen(&self) -> f32 {
        self.pixel * self.scale
    }
    /// A color to put on the drawing. It keeps its color picker.
    pub fn tool_color(&self, name: &str, default: [f32; 4]) -> Color {
        let color = find(self.tool_values, name).and_then(|v| Color::read(v.clone()).ok());
        color.unwrap_or_else(|| crate::pickers::wheel(default))
    }

    /// What is on the drawing that this node shows. `None` if it has none, or
    /// its file is missing.
    pub fn art(&self) -> Option<&'a Art> {
        Some(self.cel?.art.as_ref()?.own(self.own))
    }
    /// The strokes of the Brush node that this one gets its timing from, or else of
    /// the first one in the drawing.
    pub fn brush_strokes(&self) -> &'a [Stroke] {
        self.cel.and_then(|c| c.art.as_ref()).map_or(&[], |a| &a.own(self.brush).strokes)
    }
    /// The drawing that this node shows, for its output with the timing.
    pub fn shown(&self) -> Option<Shown> {
        Some(Shown { name: self.cel?.name.as_str().into(), cel: self.cel_id.cloned() })
    }
    /// The same, to tell whether it is still the same one.
    pub fn cel(&self) -> Option<&'a Arc<Cel>> {
        self.cel
    }
    /// For tools: the names of the pegs on all drawings of the layer.
    pub fn peg_names(&self) -> &'a [String] {
        self.pegs
    }
    /// The strokes in the current cel. Empty if the node has no drawing.
    pub fn strokes(&self) -> Arc<ShapeSet> {
        self.shapes.strokes.clone()
    }
    /// Whether this is for the editor, and not for a finished picture.
    pub fn is_editing(&self) -> bool {
        self.view.is_some()
    }
    /// The value of one of the node's view options.
    pub fn shows(&self, option: &ViewOption) -> bool {
        self.view.and_then(|v| v.get(option.name)).copied().unwrap_or(option.default)
    }
    /// The fills in the current cel. Empty if the node has no drawing.
    pub fn fills(&self) -> Arc<ShapeSet> {
        self.shapes.fills.clone()
    }
}

pub(crate) struct Registered {
    pub node: Box<dyn NodeType>,
    pub kernel: Kernel,
}

/// The node types available to a compiler. A copy shares the types with the
/// original, so it costs little.
#[derive(Clone)]
pub struct Registry {
    pub(crate) types: Vec<Arc<Registered>>,
    index: BTreeMap<(String, u32), usize>,
    pickers: Vec<Arc<dyn ColorPicker>>,
}

/// The value of one of a node's outputs. It fails if that isn't what the node says
/// it has there. An output that it doesn't have gives nothing.
pub(crate) fn checked_output(node: &dyn NodeType, eval: &Eval, name: &str) -> Result<Option<Data>, String> {
    let Some(socket) = node.outputs().iter().find(|s| s.name == name) else { return Ok(None) };
    match node.output(eval, name) {
        Some(data) if data.kind() != socket.kind => {
            Err(format!("{} returned a {} for \"{name}\", which is a {}", node.id(), data.kind().label(), socket.kind.label()))
        }
        data => Ok(data),
    }
}

fn has_matte(node: &dyn NodeType) -> bool {
    node.inputs().iter().any(|s| s.name == MATTE && s.kind == ValueType::Image)
}

impl Registered {
    pub fn takes_matte(&self) -> bool {
        has_matte(&*self.node)
    }
}

impl Registry {
    /// An effect's type, and its values without anything that depends on the view.
    pub(crate) fn eval<'a>(&'a self, effect: &Effect<'a>) -> Option<(&'a dyn NodeType, Eval<'a>)> {
        let Effect { node, frame, looped, .. } = *effect;
        let kind = self.get(&node.kind, node.kind_version)?;
        static NONE: Object = vec![];
        let shapes = CelShapes::none();
        let eval = Eval {
            params: &node.params,
            time: frame as f32,
            frame: effect.now,
            from: 0,
            page: [1920.0, 1080.0],
            rate: [24, 1],
            unit: 1.0,
            scale: 1.0,
            pixel: 1.0,
            tool: None,
            pointer: None,
            shapes,
            keys: &node.keys,
            settings: kind.settings(),
            looped,
            cel: None,
            cel_id: None,
            own: None,
            brush: None,
            tool_values: &NONE,
            colors: None,
            wired: &[],
            ask: None,
            pegs: &[],
            view: None,
            scene: None,
            media: None,
        };
        Some((kind, eval))
    }

    /// What the commands that change scenes need to know about the node types. See
    /// `Editor::set_catalog`.
    pub fn catalog(&self) -> Catalog {
        let mut out = Catalog::default();
        for node in self.types() {
            let settings = node.settings().iter().filter_map(|s| Some((s.name.to_string(), s.input.kind()?)));
            let info = NodeInfo {
                inputs: node.inputs().iter().map(|s| (s.name.to_string(), s.kind)).chain(settings).collect(),
                outputs: node.outputs().iter().map(|s| (s.name.to_string(), s.kind)).collect(),
                takes_picture: !matches!(node.role(), Role::Source | Role::Value),
                makes_picture: node.role() != Role::Value,
                in_drawing: node.in_drawing(),
                marked: node.settings().iter().filter(|s| s.marked.is_some()).map(|s| s.name.to_string()).collect(),
            };
            out.add(node.id(), node.version(), info);
        }
        out
    }

    /// The type of an input, or of a setting that can be connected.
    pub fn input_type(&self, node: &studio_model::Node, name: &str) -> Option<ValueType> {
        let kind = self.get(&node.kind, node.kind_version)?;
        let own = kind.inputs().iter().find(|s| s.name == name).map(|s| s.kind);
        own.or_else(|| kind.settings().iter().find(|s| s.name == name)?.input.kind())
    }
    pub fn output_type(&self, node: &studio_model::Node, name: &str) -> Option<ValueType> {
        let kind = self.get(&node.kind, node.kind_version)?;
        kind.outputs().iter().find(|s| s.name == name).map(|s| s.kind)
    }

    /// Every number of an effect that can have keyframes: its name, a label if
    /// it is a setting, and its value now.
    pub fn numbers(&self, effect: &Effect) -> Vec<(String, Option<&'static str>, f32)> {
        let Some((kind, eval)) = self.eval(effect) else { return vec![] };
        let settings = kind.settings().iter().filter(|s| s.animates).filter_map(|s| match s.input {
            Input::Number { default, .. } => Some((s.name.to_string(), Some(s.label), eval.number(s.name, default))),
            _ => None,
        });
        let more = kind.more_numbers(&eval).into_iter().map(|(name, default)| {
            let value = eval.number(&name, default);
            (name, None, value)
        });
        settings.chain(more).collect()
    }

    /// The lists of an effect that can have keyframes, each with what it is now.
    pub fn lists(&self, effect: &Effect) -> Vec<(&'static str, Arc<[f32]>)> {
        let Some((kind, eval)) = self.eval(effect) else { return vec![] };
        kind.settings().iter().filter(|s| s.input == Input::List).map(|s| (s.name, eval.list(s.name))).collect()
    }

    pub fn empty() -> Registry {
        Registry { types: vec![], index: BTreeMap::new(), pickers: vec![] }
    }

    /// A registry with the built-in nodes, which are added like any others.
    pub fn builtin() -> Registry {
        let mut r = Registry::empty();
        for node in crate::builtin::all() {
            r.add(node).expect("built-in nodes are valid");
        }
        for picker in crate::pickers::all() {
            r.add_picker(picker).expect("built-in color pickers are valid");
        }
        r
    }

    /// Makes a color picker available.
    pub fn add_picker(&mut self, picker: Box<dyn ColorPicker>) -> Result<(), String> {
        if self.picker(picker.id(), picker.version()).is_some() {
            return Err(format!("{}@{} is already registered", picker.id(), picker.version()));
        }
        self.pickers.push(picker.into());
        Ok(())
    }
    /// The color pickers, in the order they were added.
    pub fn pickers(&self) -> impl Iterator<Item = &dyn ColorPicker> {
        self.pickers.iter().map(|p| &**p)
    }
    pub fn picker(&self, id: &str, version: u32) -> Option<&dyn ColorPicker> {
        self.pickers().find(|p| p.id() == id && p.version() == version)
    }

    /// The view options of every node type, each once.
    pub fn view_options(&self) -> Vec<ViewOption> {
        let mut out: Vec<ViewOption> = vec![];
        for option in self.types().flat_map(|t| t.view_options()) {
            if !out.iter().any(|o| o.name == option.name) {
                out.push(*option);
            }
        }
        out
    }

    /// Checks a node type and makes it available.
    pub fn add(&mut self, node: Box<dyn NodeType>) -> Result<(), String> {
        let name = format!("{}@{}", node.id(), node.version());
        let key = (node.id().to_string(), node.version());
        if self.index.contains_key(&key) {
            return Err(format!("{name} is already registered"));
        }
        for (i, (param, _)) in node.params().iter().enumerate() {
            let named = |p: &&(&str, GpuType)| p.0 == *param;
            if !crate::kernel::is_plain_name(param) || node.params()[..i].iter().any(|p| named(&p)) {
                return Err(format!("{name}: \"{param}\" can't be used as a parameter name"));
            }
        }
        let sockets = || node.inputs().iter().map(|s| s.name).chain(node.settings().iter().map(|s| s.name));
        if let Some(twice) = sockets().enumerate().find_map(|(i, s)| (s == "image" || sockets().take(i).any(|o| o == s)).then_some(s)) {
            return Err(format!("{name}: there are two inputs called \"{twice}\""));
        }
        let outputs = || node.outputs().iter().map(|s| s.name);
        if let Some(twice) = outputs().enumerate().find_map(|(i, s)| (s == IMAGE || outputs().take(i).any(|o| o == s)).then_some(s)) {
            return Err(format!("{name}: there are two outputs called \"{twice}\""));
        }
        // A node without an image is never drawn.
        let none = "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(0.0); }";
        let code = if node.role() == Role::Value { none } else { node.kernel() };
        let kernel = Kernel::parse(code, node.role(), has_matte(&*node)).map_err(|e| format!("{name}: {e}"))?;
        self.index.insert(key, self.types.len());
        self.types.push(Arc::new(Registered { node, kernel }));
        Ok(())
    }

    /// Adds everything that a plugin has, or nothing if something in it is wrong.
    /// Its types must be called `<plugin>.<name>`, so that two plugins never get in
    /// each other's way, and a missing type says which plugin it is from.
    pub fn add_plugin(&mut self, plugin: &str, nodes: Vec<Box<dyn NodeType>>) -> Result<(), String> {
        if plugin == CORE || !studio_model::is_plugin_id(plugin) {
            return Err(format!("\"{plugin}\" can't be the ID of a plugin"));
        }
        let mut new = self.clone();
        for node in nodes {
            if plugin_of(node.id()) != Some(plugin) {
                return Err(format!("{} must start with \"{plugin}.\"", node.id()));
            }
            new.add(node)?;
        }
        *self = new;
        Ok(())
    }

    /// The whole WGSL for one node type with nothing connected to it, to check it by
    /// itself. `None` if it isn't there or makes no picture.
    pub fn shader(&self, id: &str, version: u32) -> Option<Arc<str>> {
        crate::shader::alone(self, self.find(id, version)?)
    }

    /// The newest version of every node type, for lists to add one from. Scenes can
    /// still have the older ones.
    pub fn newest_types(&self) -> impl Iterator<Item = &dyn NodeType> {
        self.types().filter(|t| self.newest(t.id()).is_some_and(|n| n.version() == t.version()))
    }
    /// The newest version of a node type, for a new node.
    pub fn newest(&self, id: &str) -> Option<&dyn NodeType> {
        let of_id = (id.to_string(), 0)..=(id.to_string(), u32::MAX);
        self.index.range(of_id).next_back().map(|(_, i)| &*self.types[*i].node)
    }

    /// Every node type, in the order they were added.
    pub fn types(&self) -> impl Iterator<Item = &dyn NodeType> {
        self.types.iter().map(|t| &*t.node)
    }
    pub fn get(&self, id: &str, version: u32) -> Option<&dyn NodeType> {
        self.find(id, version).map(|i| &*self.types[i].node)
    }

    pub(crate) fn find(&self, id: &str, version: u32) -> Option<usize> {
        self.index.get(&(id.to_string(), version)).copied()
    }
}
