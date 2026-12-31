//! The strokes of a drawing, and everything that draws and changes them. The
//! sketch uses the same tools, on a list of strokes of its own.

use super::brush::{Brush, shape};
use super::brushes::PRESETS;
use super::erase::{Amount, Eraser};
use super::reshape::Reshaping;
use super::restyle::{self, Restyling};
use super::select::{self, Lasso, SELECT};
use super::{NO_ART, SOFT_BLACK, copied, shapes_area, tolerance};
use crate::area::Area;
use crate::color::Swatches;
use crate::ink;
use crate::node::{
    Changes, Data, Eval, Field, FieldInput, Gesture, GpuType, GpuValue, Line, NodeType, Overlay, Pointer, ToolPreset, Preview, Role, Section, Setting, Socket, Style,
    Tool, ValueType,
};
use crate::shape::Shape;
use crate::tips::TIPS;
use std::sync::Arc;
use studio_model::json::{Object, Value};
use studio_model::{Art, Id, PathPoint, Record, Stroke as Line2d, StrokePoint, TIMING};
use studio_model::commands::STROKES;

/// The Brush node, with the strokes of a drawing. Its ID is from when it was
/// called Stroke.
pub struct BrushNode;

/// The strokes of a drawing that tools work on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum On {
    Strokes,
    Sketch,
}

impl On {
    pub fn of(self, art: &Art) -> &[Line2d] {
        match self {
            On::Strokes => &art.strokes,
            On::Sketch => &art.sketches,
        }
    }
    /// The ones of the drawing that a node shows.
    pub fn here<'a>(self, eval: &Eval<'a>) -> &'a [Line2d] {
        eval.art().map_or(&[], |a| self.of(a))
    }
    fn list(self, art: &mut Art) -> &mut Vec<Line2d> {
        match self {
            On::Strokes => &mut art.strokes,
            On::Sketch => &mut art.sketches,
        }
    }
    /// The drawing with other strokes.
    pub fn with(self, eval: &Eval, strokes: Vec<Line2d>) -> Option<Art> {
        let mut art = eval.art()?.clone();
        *self.list(&mut art) = strokes;
        Some(art)
    }
    /// The color to draw with, which is this one until the user picks another.
    pub fn color(self) -> [f32; 4] {
        match self {
            On::Strokes => SOFT_BLACK,
            On::Sketch => super::sketch::BLUE,
        }
    }
}

pub const BRUSH: &str = "brush";
pub(super) const ERASER: &str = "eraser";
pub(super) const SHAPES: &str = "shapes";
pub(super) const RESHAPE: &str = "reshape";
pub(super) const RESTYLE: &str = "restyle";
pub(super) const PICK: &str = "pick";

pub(super) const SIZE: Setting = Setting::size("size", "Size", 8.0, 0.5, 200.0);
const LIGHTEST: Setting = Setting::slider("lightest", "Lightest", 10.0, 0.0, 100.0).hint("How wide the lightest touch is, as a percentage of full pressure");
pub(super) const AMOUNTS: [&str; 3] = ["Touched part", "Up to crossings", "Whole strokes"];
pub(super) const FORMS: [&str; 3] = ["Line", "Rectangle", "Ellipse"];

/// Whether a value was set to something else than the first choice, or above 0.
fn has(values: &Object, name: &str, first: &str) -> bool {
    let value = values.iter().find(|(key, _)| key == name).map(|(_, v)| v);
    value.is_some_and(|v| v.as_str().map_or_else(|_| v.as_float().is_ok_and(|n| n > 0.0), |s| s != first))
}
fn is_line(values: &Object) -> bool {
    !has(values, "tip", TIPS[0])
}

const PEN: &[Setting] = &[
    LIGHTEST,
    ink::FAINTEST,
    Setting::slider("feel", "Feel", 0.0, -100.0, 100.0).hint("Below 0, a light touch does more. Above 0, you have to press harder"),
    Setting::slider("speed", "Speed", 0.0, -100.0, 100.0).hint("Below 0, fast strokes are thinner. Above 0, slow ones are"),
];
const PATH: &[Setting] = &[
    Setting::slider("taperIn", "Taper in", 0.0, 0.0, 100.0).hint("Over how much of its length a stroke grows to its full width, as a percentage"),
    Setting::slider("taperOut", "Taper out", 0.0, 0.0, 100.0).hint("Over how much of its length a stroke gets thin at the end, as a percentage"),
    Setting::slider("string", "Pull string", 0.0, 0.0, 200.0).hint("The pen pulls the brush on a string this long, in points on the screen. For slow and exact curves"),
    Setting::switch("behind", "Draw behind", false).hint("Puts new strokes behind the others on this drawing"),
];
pub(super) const SECTIONS: &[Section] = &[
    Section::new("Pen", PEN),
    Section::new("Path", PATH),
    Section::new("Tip", ink::TIP),
    Section { matters: |v| !is_line(v), ..Section::new("Stamps", ink::STAMPS) },
    Section::new("Edge", ink::EDGE),
    Section { matters: is_line, ..Section::new("Bristles", ink::BRISTLES) },
    Section::new("Grain", ink::GRAIN),
    Section::new("Color", ink::COLORS),
];

/// The brush as far as the hand has something to do with it.
fn hand(eval: &Eval, straight: bool) -> Brush {
    let part = |name| eval.tool_number(name, 0.0) / 100.0;
    let screen = eval.screen();
    let smoothing = part("smoothing");
    Brush {
        size: eval.tool_number("size", 8.0),
        lightest: eval.tool_number("lightest", 10.0) / 100.0,
        feel: part("feel"),
        speed: part("speed"),
        // Small values can be told apart better.
        smoothing: smoothing * smoothing * 160.0 * screen,
        string: eval.tool_number("string", 0.0) * screen,
        taper: [part("taperIn"), part("taperOut")],
        straight,
        pixel: screen,
    }
}

/// A number that belongs to a stroke, for everything random about it.
fn seed(id: &Id) -> u32 {
    id.as_str().bytes().fold(2_166_136_261, |n: u32, b| (n ^ u32::from(b)).wrapping_mul(16_777_619))
}

/// Widths that change less than this over all pressures say too little about the
/// pressure to get an opacity from them.
const SAME: f32 = 0.95;

/// Makes a stroke from pen input, with a brush.
fn drawn(points: &[([f32; 2], Option<f32>)], hand: &Brush, values: &Object, id: &Id, scale: f32, tolerance: f32) -> Line2d {
    let faintest = values.iter().find(|(key, _)| key == "faintest").and_then(|(_, v)| v.as_float().ok()).unwrap_or(100.0) / 100.0;
    let full = hand.size * scale;
    let brush = ink::save(values, full, hand.lightest, scale, seed(id));
    let color = crate::pickers::wheel(SOFT_BLACK);
    let line = |points, pencil| Line2d { id: id.clone(), color: color.clone(), points, pencil, brush: brush.clone(), extra: vec![] };
    if hand.lightest < SAME || faintest >= 1.0 {
        return line(shape(points, hand, scale, tolerance), None);
    }
    // One width, and the points have the opacity instead. That is fitted as if it was a width, so that a step in it too
    // small to be seen needs no point of its own.
    let most = 100.0 * tolerance;
    let mut points = shape(points, &Brush { size: most / scale, lightest: faintest, ..*hand }, scale, tolerance);
    points.iter_mut().for_each(|p| p.width = (p.width / most).clamp(0.0, 1.0));
    line(points, Some(full))
}

/// The tools of a node that draws with brushes. The first letter, label, hint and
/// icon are those of its brush.
macro_rules! tools {
    ($key:literal, $label:literal, $hint:literal, $icon:expr, $color:expr) => {
        const {
            use $crate::drawing::{reshape::HOW, restyle::WHAT, select::{REACH, SELECT}, stroke::*};
            use $crate::{icons, ink};
            const COLOR: Setting = Setting::color("color", "Color", $color);
            &[
                Tool {
                    key: Some($key),
                    settings: &[
                        SIZE,
                        ink::OPACITY,
                        Setting::slider("smoothing", "Stabilizer", 0.0, 0.0, 100.0).hint("Takes out the shaking of the hand. The line stays with the pen"),
                        COLOR,
                    ],
                    more: SECTIONS,
                    keeps: &["smoothing", "string", "behind"],
                    size: Some("size"),
                    draws: true,
                    stays: true,
                    ..Tool::new(BRUSH, $label, $hint, $icon)
                },
                Tool {
                    key: Some('E'),
                    settings: &[Setting::size("eraser", "Size", 30.0, 0.5, 200.0), Setting::choice("amount", "Erase", &AMOUNTS)],
                    size: Some("eraser"),
                    stays: true,
                    returns: true,
                    ..Tool::new(ERASER, "Eraser", "Erase parts of the strokes on this drawing, what sticks out behind a crossing, or whole strokes", icons::ERASER)
                },
                Tool {
                    key: Some('U'),
                    settings: &[Setting::choice("form", "Shape", &FORMS), SIZE, ink::OPACITY, COLOR],
                    draws: true,
                    stays: true,
                    ..Tool::new(SHAPES, "Shapes", "Draw a shape with the brush. Shift makes it even, and Ctrl draws it from the middle", icons::SHAPES)
                },
                Tool {
                    key: Some('R'),
                    settings: &[
                        Setting::choice("how", "Effect", &HOW),
                        Setting::size("reach", "Size", 60.0, 2.0, 500.0),
                        Setting::slider("strength", "Strength", 50.0, 1.0, 100.0),
                    ],
                    size: Some("reach"),
                    stays: true,
                    ..Tool::new(RESHAPE, "Reshape", "Push strokes around, smooth them, or make them thicker or thinner", icons::RESHAPE)
                },
                Tool {
                    key: Some('K'),
                    settings: &[Setting::choice("what", "Change", &WHAT), COLOR],
                    stays: true,
                    ..Tool::new(RESTYLE, "Restyle", "Click strokes, or draw across them, to give them the brush that is chosen now", icons::RESTYLE)
                },
                Tool {
                    key: Some('V'),
                    settings: &[Setting::choice("within", "Select", &REACH).hint("How much of a stroke has to be inside of the line")],
                    stays: true,
                    ..Tool::new(SELECT, "Select", "Draw around strokes to select them, or click one. Shift adds more, and Ctrl takes some away", icons::LASSO)
                },
                Tool {
                    key: Some('Y'),
                    stays: true,
                    ..Tool::new(PICK, "Pick brush", "Click a stroke to go on with its brush, size and color", icons::PICK)
                },
            ]
        }
    };
}
pub(super) use tools;

/// Starts to use one of these tools.
pub fn gesture(on: On, eval: &Eval) -> Option<Box<dyn Gesture>> {
    match eval.tool? {
        BRUSH => Some(Box::new(Drawing { on, points: vec![], id: Id::new("s"), straight: false, steps: false })),
        ERASER => {
            let radius = eval.tool_number("eraser", 30.0) / 2.0 * eval.scale;
            let amount = [Amount::Touched, Amount::ToCrossings, Amount::Whole][eval.tool_choice("amount", &AMOUNTS)];
            Some(Box::new(Erasing { on, eraser: Eraser::new(on.here(eval), radius).with(amount) }))
        }
        SHAPES => Some(Box::new(Forming { on, form: eval.tool_choice("form", &FORMS), from: None, to: [0.0; 2], even: false, middle: false, id: Id::new("s") })),
        RESHAPE => Some(Box::new(Reshaping::new(on, eval))),
        RESTYLE => Some(Box::new(Restyling::new(on, eval))),
        SELECT => Some(Box::new(Lasso::new(on, eval))),
        _ => None,
    }
}

/// What a click does with the tools that aren't used by dragging.
pub fn pointer(on: On, eval: &Eval, pointer: &Pointer) -> Changes {
    if eval.tool == Some(PICK) { restyle::pick(on, eval, pointer, BRUSH) } else { Changes::none() }
}

/// Shows which stroke would be picked, and which are selected.
pub fn overlay(on: On, eval: &Eval) -> Overlay {
    if eval.tool == Some(SELECT) {
        return Overlay { lines: select::lines(on, eval), handles: vec![] };
    }
    let strokes = on.here(eval);
    let near = eval.pointer.filter(|_| eval.tool == Some(PICK)).and_then(|p| restyle::nearest(strokes, p, 12.0 * eval.unit));
    let lines = near.map(|i| Line { points: restyle::path(&strokes[i]), style: Style::Main }).into_iter().collect();
    Overlay { lines, handles: vec![] }
}

impl NodeType for BrushNode {
    fn id(&self) -> &str {
        "core.stroke"
    }
    fn label(&self) -> &str {
        "Brush"
    }
    fn group(&self) -> &str {
        "Drawing"
    }
    fn in_drawing(&self) -> bool {
        true
    }
    fn role(&self) -> Role {
        Role::Source
    }
    fn inputs(&self) -> &[Socket] {
        // The program looks at this one itself, since every node with this
        // drawing follows it.
        const { &[Socket::new(TIMING, "Timing", ValueType::Timing)] }
    }
    fn outputs(&self) -> &[Socket] {
        const { &[Socket::new(TIMING, "Timing", ValueType::Timing), Socket::new(STROKES, "Strokes", ValueType::Shapes)] }
    }
    fn output(&self, eval: &Eval, name: &str) -> Option<Data> {
        if name == TIMING {
            // The drawing that shows now, whether this node has its frames from
            // the timeline or from another node.
            return eval.shown().map(Data::Timing);
        }
        Some(Data::Shapes(Arc::new(eval.art()?.strokes.clone())))
    }

    fn tools(&self) -> &[Tool] {
        tools!('B', "Brush", "Draw strokes. Hold Shift for a straight one, and Ctrl as well for steps of 15 degrees", icons::BRUSH, SOFT_BLACK)
    }
    fn first_tool(&self, _eval: &Eval) -> Option<&'static str> {
        Some(BRUSH)
    }
    fn tool_starting(&self, colors: &Swatches) -> Object {
        let line = colors.find(|name| name.eq_ignore_ascii_case("line"));
        line.map_or(vec![], |c| vec![("color".into(), c.write())])
    }
    fn presets(&self) -> &[ToolPreset] {
        PRESETS
    }
    fn sample(&self, tool: &str, values: &Object, ink: [u8; 3], size: [usize; 2]) -> Option<Vec<[u8; 4]>> {
        (tool == BRUSH).then(|| sample(values, ink, size))
    }
    fn gesture(&self, eval: &Eval) -> Option<Box<dyn Gesture>> {
        gesture(On::Strokes, eval)
    }
    fn pointer(&self, eval: &Eval, at: &Pointer) -> Changes {
        pointer(On::Strokes, eval, at)
    }
    fn overlay(&self, eval: &Eval) -> Overlay {
        overlay(On::Strokes, eval)
    }
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        select::fields(On::Strokes, eval)
    }
    fn field(&self, eval: &Eval, id: &str, _input: &FieldInput) -> Changes {
        select::field(On::Strokes, eval, id)
    }

    fn copy(&self, eval: &Eval) -> Option<Value> {
        eval.art().filter(|a| !a.strokes.is_empty())?;
        Some(On::Strokes.only(select::parted(On::Strokes, eval).0).write())
    }
    fn paste(&self, eval: &Eval, value: &Value) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::say(NO_ART) };
        let new = copied(value);
        if new.strokes.is_empty() {
            return Changes::say("There are no strokes in what was copied. Select the node that it was copied from");
        }
        art.strokes.extend(new.strokes);
        Changes::draw("Paste strokes", art)
    }
    fn clear(&self, eval: &Eval) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::say(NO_ART) };
        art.strokes = select::parted(On::Strokes, eval).1;
        Changes::draw("Clear strokes", art)
    }

    fn params(&self) -> &[(&str, GpuType)] {
        &[("shapes", GpuType::Shapes)]
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        vec![GpuValue::Shapes(eval.strokes())]
    }
    fn area(&self, values: &[GpuValue], _input: Area) -> Area {
        shapes_area(values)
    }
    fn kernel(&self) -> &str {
        "
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    return strokes_color(params.shapes, p, ctx);
}"
    }
}

/// Adds a stroke to the drawing, in front of the others or behind them.
fn with_stroke(on: On, eval: &Eval, stroke: Line2d) -> Option<Art> {
    let mut art = eval.art()?.clone();
    let list = on.list(&mut art);
    let at = if eval.tool_switch("behind", false) { 0 } else { list.len() };
    list.insert(at, stroke);
    Some(art)
}
fn preview(on: On, eval: &Eval, stroke: Line2d) -> Preview {
    if eval.tool_switch("behind", false) && !stroke.points.is_empty() {
        return Preview { art: with_stroke(on, eval, stroke), ..Preview::default() };
    }
    Preview { stroke: Some(stroke), ..Preview::default() }
}
fn finish(on: On, eval: &Eval, stroke: Line2d, label: &'static str) -> Changes {
    if stroke.points.is_empty() {
        return Changes::none();
    }
    with_stroke(on, eval, stroke).map_or(Changes::none(), |art| Changes::draw(label, art))
}

/// Turns a line so that its angle is a multiple of 15 degrees.
fn in_steps(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let d = [to[0] - from[0], to[1] - from[1]];
    let step = std::f32::consts::PI / 12.0;
    let (sin, cos) = ((d[1].atan2(d[0]) / step).round() * step).sin_cos();
    let along = d[0] * cos + d[1] * sin;
    [from[0] + along * cos, from[1] + along * sin]
}

/// A stroke that is being drawn.
struct Drawing {
    on: On,
    points: Vec<([f32; 2], Option<f32>)>,
    id: Id,
    straight: bool,
    /// Whether a straight one only has some angles.
    steps: bool,
}

impl Drawing {
    fn stroke(&self, eval: &Eval) -> Line2d {
        let mut points = self.points.clone();
        if self.straight && self.steps
            && let [first, .., last] = &mut points[..]
        {
            last.0 = in_steps(first.0, last.0);
        }
        let stroke = drawn(&points, &hand(eval, self.straight), eval.tool_values(), &self.id, eval.scale, tolerance(eval));
        Line2d { color: eval.tool_color("color", self.on.color()), ..stroke }
    }
}

impl Gesture for Drawing {
    fn pen(&mut self, _eval: &Eval, pointer: &Pointer) {
        (self.straight, self.steps) = (pointer.shift, pointer.ctrl);
        self.points.push((pointer.at, pointer.pressure));
    }
    /// A stroke ends at its last valid point.
    fn outside(&mut self) -> bool {
        false
    }
    fn preview(&mut self, eval: &Eval) -> Preview {
        preview(self.on, eval, self.stroke(eval))
    }
    fn finish(self: Box<Self>, eval: &Eval) -> Changes {
        finish(self.on, eval, self.stroke(eval), "Draw stroke")
    }
}

/// A line, a rectangle or an ellipse that is being drawn.
struct Forming {
    on: On,
    form: usize,
    from: Option<[f32; 2]>,
    to: [f32; 2],
    even: bool,
    /// Whether it starts in the middle.
    middle: bool,
    id: Id,
}

impl Forming {
    fn stroke(&self, eval: &Eval) -> Line2d {
        let (from, mut to) = (self.from.unwrap_or(self.to), self.to);
        let mut size = [to[0] - from[0], to[1] - from[1]];
        if self.form > 0 && self.even {
            let most = size[0].abs().max(size[1].abs());
            size = size.map(|n| if n < 0.0 { -most } else { most });
        }
        let start = if self.middle { [from[0] - size[0], from[1] - size[1]] } else { from };
        if self.middle {
            size = size.map(|n| 2.0 * n);
        }
        if self.form == 0 && self.even {
            to = in_steps(from, to);
            size = [to[0] - start[0], to[1] - start[1]];
        }
        let end = [start[0] + size[0], start[1] + size[1]];
        let nothing = size == [0.0; 2];
        let line: Vec<_> = if nothing { vec![] } else { vec![(start, None), (end, None)] };
        let stroke = drawn(&line, &Brush { speed: 0.0, ..hand(eval, true) }, eval.tool_values(), &self.id, eval.scale, tolerance(eval));
        let width = if stroke.pencil.is_some() { 1.0 } else { eval.tool_number("size", 8.0) * eval.scale };
        let point = |position, handle: [f32; 2]| StrokePoint { path: PathPoint { position, handle_in: handle.map(|n| -n), handle_out: handle }, width };
        let points = match self.form {
            _ if nothing => vec![],
            0 => stroke.points,
            1 => [start, [end[0], start[1]], end, [start[0], end[1]], start].map(|p| point(p, [0.0; 2])).to_vec(),
            _ => {
                let radius = size.map(|n| n / 2.0);
                let handle = 0.552_284_8;
                let around = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0], [1.0, 0.0]];
                around.map(|[x, y]: [f32; 2]| point([start[0] + radius[0] * (1.0 + x), start[1] + radius[1] * (1.0 + y)], [-y * handle * radius[0], x * handle * radius[1]])).to_vec()
            }
        };
        Line2d { color: eval.tool_color("color", self.on.color()), points, ..stroke }
    }
}

impl Gesture for Forming {
    fn pen(&mut self, _eval: &Eval, pointer: &Pointer) {
        self.from.get_or_insert(pointer.at);
        (self.to, self.even, self.middle) = (pointer.at, pointer.shift, pointer.ctrl);
    }
    fn preview(&mut self, eval: &Eval) -> Preview {
        preview(self.on, eval, self.stroke(eval))
    }
    fn finish(self: Box<Self>, eval: &Eval) -> Changes {
        finish(self.on, eval, self.stroke(eval), "Draw shape")
    }
}

struct Erasing {
    on: On,
    eraser: Eraser,
}

impl Erasing {
    fn art(&self, eval: &Eval) -> Option<Art> {
        self.on.with(eval, self.eraser.strokes())
    }
}

impl Gesture for Erasing {
    fn pen(&mut self, _eval: &Eval, pointer: &Pointer) {
        self.eraser.move_to(pointer.at);
    }
    /// Erasing goes on after places that don't show the drawing.
    fn outside(&mut self) -> bool {
        self.eraser.lift();
        true
    }
    fn preview(&mut self, eval: &Eval) -> Preview {
        let art = if self.eraser.take_news() { self.art(eval) } else { None };
        Preview { art, ..Preview::default() }
    }
    fn finish(self: Box<Self>, eval: &Eval) -> Changes {
        if !self.eraser.changed() {
            return Changes::say("No strokes were erased. The eraser only works on the selected drawing");
        }
        self.art(eval).map_or(Changes::none(), |art| Changes::draw("Erase", art))
    }
}

/// What a brush does in a small picture: a wave with more pressure in the middle.
fn sample(values: &Object, ink: [u8; 3], [wide, tall]: [usize; 2]) -> Vec<[u8; 4]> {
    let number = |name: &str, default: f32| values.iter().find(|(key, _)| key == name).and_then(|(_, v)| v.as_float().ok()).unwrap_or(default);
    let (w, h) = (wide as f32, tall as f32);
    let size = number("size", 8.0).max(0.1);
    // Everything gets smaller together if the brush doesn't fit.
    let stamps = !is_line(values);
    let spread = if stamps { 1.0 + number("scatter", 0.0) / 100.0 * 1.4 } else { 1.0 };
    let most = h * if stamps { 0.5 } else { 0.42 } / spread.powf(0.6);
    let shown = size.clamp((h * if stamps { 0.2 } else { 0.05 }).min(most), most);
    let scale = shown / size;
    let points: Vec<_> = (0..=120).map(|i| {
        let t = i as f32 / 120.0;
        let edge = (shown * 0.6).max(h * 0.12);
        let x = edge + (w - 2.0 * edge) * t;
        let y = h / 2.0 - (h * 0.42 - (shown * 0.5).min(h * 0.3)) * (t * std::f32::consts::TAU).sin();
        ([x, y], Some((0.12 + 0.95 * (t * std::f32::consts::PI).sin()).min(1.0)))
    }).collect();
    let part = |name| number(name, 0.0) / 100.0;
    let hand = Brush { feel: part("feel"), taper: [part("taperIn"), part("taperOut")], ..Brush::plain(size, number("lightest", 10.0) / 100.0) };
    let mut stroke = drawn(&points, &hand, values, &Id::parse("s-sample").expect("is valid"), scale, 0.05);
    // A plain line has no brush, but `color_at` needs one, even without settings.
    if stroke.brush.is_empty() {
        stroke.brush = vec![("seed".into(), Value::int(0))];
    }
    let mut out = vec![[ink[0], ink[1], ink[2], 0]; wide * tall];
    let Some(shape) = Shape::stroke(&stroke) else { return out };
    // Gray has no hue to vary.
    let base = if part("hue") > 0.0 { [0.85, 0.25, 0.1, 1.0] } else { [0.0, 0.0, 0.0, 1.0] };
    const FINE: usize = 3;
    for (i, pixel) in out.iter_mut().enumerate() {
        let (x, y) = ((i % wide) as f32, (i / wide) as f32);
        let mut sum = [0.0f32; 4];
        for n in 0..FINE * FINE {
            let at = |k: usize| (k as f32 + 0.5) / FINE as f32;
            let c = ink::color_at(&shape, base, [x + at(n % FINE), y + at(n / FINE)]);
            sum = std::array::from_fn(|k| sum[k] + c[k] / (FINE * FINE) as f32);
        }
        let alpha = sum[3].clamp(0.0, 1.0);
        if alpha > 0.0 {
            // Changes in lightness show as such on the color of the picture.
            let linear = |k: usize| (sum[k] / sum[3]).clamp(0.0, 1.0);
            let screen = |n: f32| if n <= 0.0031308 { 12.92 * n } else { 1.055 * n.powf(1.0 / 2.4) - 0.055 };
            let color: [u8; 3] = std::array::from_fn(|k| {
                let own = if part("hue") > 0.0 { 0.0 } else { f32::from(ink[k]) / 255.0 };
                ((own + (1.0 - own) * screen(linear(k))) * 255.0).round() as u8
            });
            *pixel = [color[0], color[1], color[2], (alpha * 255.0).round() as u8];
        }
    }
    out
}
