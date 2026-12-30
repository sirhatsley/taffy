//! The nodes that hold a drawing: its strokes, with pegs, its fills, and a sketch. Their
//! tools only use what every plugin can use, like the effects do.

mod brush;
mod curve;
mod erase;
mod fill;
mod fit;
mod region;
mod sketch;

use crate::area::Area;
use crate::color::Swatches;
use crate::node::{
    Action, Changes, Data, Drag, Eval, Field, FieldInput, FieldKind, Gesture, GpuType, GpuValue, Handle, Line, Look, NodeType, Overlay,
    Pointer, Preview, Role, Setting, Socket, Style, Tool, ValueType,
};
use crate::icons;
use crate::pickers;
use brush::{Brush, shape};
use erase::Eraser;
pub use sketch::Sketch;
use std::sync::{Arc, Mutex};
use studio_model::json::{Object, Value};
use studio_model::{Art, Id, Peg, Record, Stroke as Line2d, TIMING};

const SHAPES_KERNEL: &str = "
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    return shapes_color(params.shapes, p);
}";

const SOFT_BLACK: [f32; 4] = [0.01, 0.01, 0.02, 1.0];
const GRAY: [f32; 4] = [0.5, 0.5, 0.5, 1.0];

/// The area of a node whose only value is a list of shapes.
fn shapes_area(values: &[GpuValue]) -> Area {
    match values {
        [GpuValue::Shapes(shapes)] => shapes.area(),
        _ => Area::EVERYWHERE,
    }
}

/// How far a stroke may be from where the pen went: finer than can be seen now,
/// but no finer than is ever useful.
fn tolerance(eval: &Eval) -> f32 {
    (0.35 * eval.pixel).clamp(0.02, 0.7) * eval.scale
}

/// Reads what `copy` returned, with new IDs.
fn copied(value: &Value) -> Art {
    let mut art = Art::read(value.clone()).unwrap_or_default();
    art.strokes.iter_mut().chain(&mut art.lines).chain(&mut art.sketches).for_each(|s| s.id = Id::new("s"));
    art.fills.iter_mut().for_each(|f| f.id = Id::new("f"));
    art
}

const NO_ART: &str = "There is no drawing on this frame";

/// The strokes of a drawing, and its pegs.
pub struct Stroke;

const BRUSH: &str = "brush";
const ERASER: &str = "eraser";
const PEG: &str = "peg";

impl Stroke {
    /// The pegs' handles are numbered in the order they are saved.
    fn pegs<'a>(&self, eval: &Eval<'a>) -> &'a [Peg] {
        eval.art().map_or(&[], |a| &a.pegs)
    }
    /// The name for the next peg: one that other drawings on the layer have and
    /// this one doesn't, or else a new one.
    fn next_name(&self, eval: &Eval) -> String {
        let here = |name: &String| self.pegs(eval).iter().any(|p| p.name == *name);
        let missing = eval.peg_names().iter().find(|n| !here(n)).cloned();
        let free = |n: &String| !here(n) && !eval.peg_names().contains(n);
        missing.or_else(|| (1..).map(|n| format!("peg-{n}")).find(free)).expect("there is always another number")
    }
}

impl NodeType for Stroke {
    fn id(&self) -> &str {
        "core.stroke"
    }
    fn label(&self) -> &str {
        "Stroke"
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
        const { &[Socket::new("strokes", "Strokes", ValueType::Shapes)] }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        Some(Data::Shapes(Arc::new(eval.art()?.strokes.clone())))
    }

    fn tools(&self) -> &[Tool] {
        const {
            &[
                Tool {
                    key: Some('B'),
                    settings: &[
                        Setting::size("size", "Size", 8.0, 0.5, 200.0),
                        Setting::slider("lightest", "Lightest", 10.0, 0.0, 100.0)
                            .hint("How wide the lightest touch is, as a percentage of full pressure"),
                        Setting::color("color", "Color", SOFT_BLACK),
                    ],
                    size: Some("size"),
                    draws: true,
                    stays: true,
                    ..Tool::new(BRUSH, "Brush", "Draw strokes. Press harder for wider ones", icons::BRUSH)
                },
                Tool {
                    key: Some('E'),
                    settings: &[Setting::size("eraser", "Size", 30.0, 0.5, 200.0)],
                    size: Some("eraser"),
                    stays: true,
                    returns: true,
                    ..Tool::new(ERASER, "Eraser", "Erase parts of the strokes on this drawing", icons::ERASER)
                },
                Tool {
                    key: Some('P'),
                    stays: true,
                    ..Tool::new(PEG, "Peg", "Click to place a peg, and drag pegs to move them. Other things can follow them", icons::PEG)
                },
            ]
        }
    }
    fn first_tool(&self, _eval: &Eval) -> Option<&'static str> {
        Some(BRUSH)
    }
    fn tool_starting(&self, colors: &Swatches) -> Object {
        let line = colors.find(|name| name.eq_ignore_ascii_case("line"));
        line.map_or(vec![], |c| vec![("color".into(), c.write())])
    }
    fn gesture(&self, eval: &Eval) -> Option<Box<dyn Gesture>> {
        match eval.tool? {
            BRUSH => Some(Box::new(Drawing { points: vec![], id: Id::new("s") })),
            ERASER => {
                let radius = eval.tool_number("eraser", 30.0) / 2.0 * eval.scale;
                Some(Box::new(Erasing { eraser: Eraser::new(eval.art().map_or(&[][..], |a| &a.strokes), radius) }))
            }
            _ => None,
        }
    }

    fn pointer(&self, eval: &Eval, pointer: &Pointer) -> Changes {
        let (Some(PEG), Some(art)) = (eval.tool, eval.art()) else { return Changes::none() };
        let mut art = art.clone();
        match pointer.action {
            Action::Press | Action::DoublePress => {
                art.pegs.push(Peg { name: self.next_name(eval), at: pointer.at, extra: vec![] });
            }
            // The one that the press made.
            Action::Drag => match art.pegs.last_mut() {
                Some(peg) => peg.at = pointer.at,
                None => return Changes::none(),
            },
            _ => return Changes::none(),
        }
        Changes::draw("Place peg", art)
    }
    fn overlay(&self, eval: &Eval) -> Overlay {
        if eval.tool != Some(PEG) {
            return Overlay::default();
        }
        let handle = |(i, peg): (usize, &Peg)| Handle { name: peg.name.clone(), ..Handle::new(i, peg.at, Look::Peg, "Drag to move this peg") };
        Overlay { lines: vec![], handles: self.pegs(eval).iter().enumerate().map(handle).collect() }
    }
    fn drag(&self, eval: &Eval, drag: &Drag) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::none() };
        let Some(peg) = art.pegs.get_mut(drag.handle) else { return Changes::none() };
        peg.at = drag.to;
        Changes::draw("Move peg", art)
    }
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        if eval.tool != Some(PEG) {
            return vec![];
        }
        let fields = self.pegs(eval).iter().enumerate().flat_map(|(i, peg)| {
            let name = Field {
                id: format!("name {i}"),
                label: String::new(),
                hint: "The peg's name. Drawings on this layer use the same name for the same peg, so renaming it changes all of them".into(),
                kind: FieldKind::Text { value: peg.name.clone() },
            };
            let remove = Field {
                id: format!("remove {i}"),
                label: "x".into(),
                hint: format!("Remove \"{}\" from this drawing", peg.name),
                kind: FieldKind::Button { enabled: true, warn: false },
            };
            [name, remove]
        });
        fields.collect()
    }
    fn field(&self, eval: &Eval, id: &str, input: &FieldInput) -> Changes {
        let Some((what, i)) = id.split_once(' ').and_then(|(what, i)| Some((what, i.parse::<usize>().ok()?))) else { return Changes::none() };
        let (Some(peg), Some(art)) = (self.pegs(eval).get(i), eval.art()) else { return Changes::none() };
        match (what, input) {
            ("name", FieldInput::Text(name)) => Changes { rename_peg: Some((peg.name.clone(), name.clone())), ..Changes::none() },
            ("remove", FieldInput::Pressed) => {
                let mut art = art.clone();
                art.pegs.remove(i);
                Changes::draw("Remove peg", art)
            }
            _ => Changes::none(),
        }
    }

    fn copy(&self, eval: &Eval) -> Option<Value> {
        let art = eval.art().filter(|a| !a.strokes.is_empty() || !a.pegs.is_empty())?;
        Some(Art { strokes: art.strokes.clone(), pegs: art.pegs.clone(), ..Art::default() }.write())
    }
    fn paste(&self, eval: &Eval, value: &Value) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::say(NO_ART) };
        let new = copied(value);
        if new.strokes.is_empty() && new.pegs.is_empty() {
            return Changes::say("There are no strokes in what was copied. Select the Fill node to paste fills");
        }
        art.strokes.extend(new.strokes);
        for peg in new.pegs {
            if !art.pegs.iter().any(|p| p.name == peg.name) {
                art.pegs.push(peg);
            }
        }
        Changes::draw("Paste strokes", art)
    }
    fn clear(&self, eval: &Eval) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::say(NO_ART) };
        (art.strokes, art.pegs) = (vec![], vec![]);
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
        SHAPES_KERNEL
    }
}

/// A stroke that is being drawn.
struct Drawing {
    points: Vec<([f32; 2], Option<f32>)>,
    id: Id,
}

impl Drawing {
    fn stroke(&self, eval: &Eval) -> Line2d {
        let brush = Brush { size: eval.tool_number("size", 8.0), lightest: eval.tool_number("lightest", 10.0) / 100.0 };
        let points = shape(&self.points, &brush, eval.scale, tolerance(eval));
        Line2d { id: self.id.clone(), color: eval.tool_color("color", SOFT_BLACK), points, pencil: None, extra: vec![] }
    }
}

impl Gesture for Drawing {
    fn pen(&mut self, _eval: &Eval, pointer: &Pointer) {
        self.points.push((pointer.at, pointer.pressure));
    }
    /// A stroke ends at its last valid point.
    fn outside(&mut self) -> bool {
        false
    }
    fn preview(&mut self, eval: &Eval) -> Preview {
        Preview { stroke: Some(self.stroke(eval)), ..Preview::default() }
    }
    fn finish(self: Box<Self>, eval: &Eval) -> Changes {
        let (Some(mut art), stroke) = (eval.art().cloned(), self.stroke(eval)) else { return Changes::none() };
        if stroke.points.is_empty() {
            return Changes::none();
        }
        art.strokes.push(stroke);
        Changes::draw("Draw stroke", art)
    }
}

struct Erasing {
    eraser: Eraser,
}

impl Erasing {
    fn art(&self, eval: &Eval) -> Option<Art> {
        Some(Art { strokes: self.eraser.strokes(), ..eval.art()?.clone() })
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

/// The fills of a drawing, and the boundary lines they were made with.
#[derive(Default)]
pub struct Fill {
    /// What shows over the picture while filling, kept until it changes.
    guides: Mutex<fill::Guides>,
}

const FILL: &str = "fill";
const LINE: &str = "line";
const GAP: Setting = Setting::slider("gap", "Gap", 20.0, 0.0, 100.0)
    .hint("The largest gap that filling closes by itself. Green lines show the gaps it will close");

impl Fill {
    /// The strokes to fill between: the drawing's own, or connected ones.
    fn outline(&self, eval: &Eval) -> Arc<Vec<Line2d>> {
        match eval.input("strokes") {
            Some(Data::Shapes(strokes)) => strokes,
            _ => Arc::new(eval.art().map_or(vec![], |a| a.strokes.clone())),
        }
    }
}

impl NodeType for Fill {
    fn id(&self) -> &str {
        "core.fill"
    }
    fn label(&self) -> &str {
        "Fill"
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
        const { &[Socket::new("strokes", "Strokes", ValueType::Shapes)] }
    }

    fn tools(&self) -> &[Tool] {
        const {
            &[
                Tool {
                    key: Some('G'),
                    settings: &[GAP, Setting::color("color", "Color", GRAY)],
                    stays: true,
                    ..Tool::new(FILL, "Fill", "Click to fill a closed area. Shift+click removes a fill", icons::FILL)
                },
                Tool {
                    key: Some('L'),
                    settings: &[GAP],
                    stays: true,
                    ..Tool::new(LINE, "Line", "Draw lines that close gaps for filling. They never show in the picture", icons::LINE)
                },
            ]
        }
    }
    fn first_tool(&self, _eval: &Eval) -> Option<&'static str> {
        Some(FILL)
    }
    fn tool_starting(&self, colors: &Swatches) -> Object {
        let other = colors.find(|name| !name.eq_ignore_ascii_case("line"));
        other.map_or(vec![], |c| vec![("color".into(), c.write())])
    }
    fn gesture(&self, eval: &Eval) -> Option<Box<dyn Gesture>> {
        (eval.tool == Some(LINE)).then(|| Box::new(Lining(vec![])) as Box<dyn Gesture>)
    }
    fn pointer(&self, eval: &Eval, pointer: &Pointer) -> Changes {
        if eval.tool != Some(FILL) || !matches!(pointer.action, Action::Press | Action::DoublePress) {
            return Changes::none();
        }
        let Some(mut art) = eval.art().cloned() else { return Changes::say(NO_ART) };
        if pointer.shift {
            return if fill::unfill(&mut art, pointer.at) {
                Changes::draw("Remove fill", art)
            } else {
                Changes::say("There is no fill here on this drawing")
            };
        }
        let outline = self.outline(eval);
        let generate = fill::needs_lines(&art, &outline);
        if generate {
            art.generate_lines_from(&outline);
        }
        let color = eval.tool_color("color", GRAY);
        match fill::fill(&mut art, pointer.at, eval.tool_number("gap", 20.0) * eval.scale, color) {
            Ok(()) => Changes::draw("Fill", art),
            // The lines stay even if the area isn't closed, to show where it is open.
            Err(e) if generate => Changes { say: Some(e.into()), ..Changes::draw("Generate lines", art) },
            Err(e) => Changes::say(e),
        }
    }
    fn overlay(&self, eval: &Eval) -> Overlay {
        let (Some(_), Some(cel)) = (eval.tool, eval.cel()) else { return Overlay::default() };
        let mut guides = self.guides.lock().unwrap_or_else(|e| e.into_inner());
        guides.update(cel, eval.tool_number("gap", 20.0) * eval.scale);
        let line = |points: &[[f32; 2]], style| Line { points: points.to_vec(), style };
        let lines = guides.lines.iter().map(|(points, generated)| line(points, if *generated { Style::Guide } else { Style::Drawn }));
        Overlay { lines: lines.chain(guides.gaps.iter().map(|g| line(g, Style::Closed))).collect(), handles: vec![] }
    }

    fn fields(&self, eval: &Eval) -> Vec<Field> {
        let (Some(_), Some(art)) = (eval.tool, eval.art()) else { return vec![] };
        let outline = self.outline(eval);
        let stale = art.lines.iter().any(Line2d::is_generated) && !art.lines_follow(&outline);
        let hint = if stale {
            "The strokes have changed since the lines were generated. Click to generate them again. Lines drawn by hand are kept"
        } else {
            "Make boundary lines along the middle of the strokes. Filling does this by itself the first time"
        };
        vec![
            Field {
                id: "generate".into(),
                label: "Generate lines".into(),
                hint: hint.into(),
                kind: FieldKind::Button { enabled: stale || !outline.is_empty(), warn: stale },
            },
            Field {
                id: "clear".into(),
                label: "Clear drawn lines".into(),
                hint: "Remove the boundary lines drawn by hand on this drawing".into(),
                kind: FieldKind::Button { enabled: art.lines.iter().any(|l| !l.is_generated()), warn: false },
            },
        ]
    }
    fn field(&self, eval: &Eval, id: &str, _input: &FieldInput) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::none() };
        if id == "generate" {
            art.generate_lines_from(&self.outline(eval));
            Changes::draw("Generate lines", art)
        } else {
            art.lines.retain(Line2d::is_generated);
            Changes::draw("Clear drawn lines", art)
        }
    }

    fn copy(&self, eval: &Eval) -> Option<Value> {
        let art = eval.art().filter(|a| !a.fills.is_empty() || !a.lines.is_empty())?;
        Some(Art { fills: art.fills.clone(), lines: art.lines.clone(), ..Art::default() }.write())
    }
    fn paste(&self, eval: &Eval, value: &Value) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::say(NO_ART) };
        let new = copied(value);
        if new.fills.is_empty() && new.lines.is_empty() {
            return Changes::say("There are no fills in what was copied. Select the Stroke node to paste strokes");
        }
        // Generated lines follow the strokes that are here.
        art.lines.extend(new.lines.into_iter().filter(|l| !l.is_generated()));
        art.fills.extend(new.fills);
        Changes::draw("Paste fills", art)
    }
    fn clear(&self, eval: &Eval) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::say(NO_ART) };
        (art.fills, art.lines) = (vec![], vec![]);
        Changes::draw("Clear fills", art)
    }

    fn params(&self) -> &[(&str, GpuType)] {
        &[("shapes", GpuType::Shapes)]
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        vec![GpuValue::Shapes(eval.fills())]
    }
    fn area(&self, values: &[GpuValue], _input: Area) -> Area {
        shapes_area(values)
    }
    fn kernel(&self) -> &str {
        SHAPES_KERNEL
    }
}

/// A boundary line that is being drawn.
struct Lining(Vec<([f32; 2], Option<f32>)>);

impl Gesture for Lining {
    fn pen(&mut self, _eval: &Eval, pointer: &Pointer) {
        self.0.push((pointer.at, None));
    }
    fn preview(&mut self, _eval: &Eval) -> Preview {
        let points: Vec<[f32; 2]> = self.0.iter().map(|p| p.0).collect();
        Preview { lines: vec![Line { points, style: Style::Drawn }], ..Preview::default() }
    }
    fn finish(self: Box<Self>, eval: &Eval) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::none() };
        let points = shape(&self.0, &Brush { size: 0.0, lightest: 1.0 }, eval.scale, tolerance(eval));
        // A click doesn't make a line.
        if points.len() < 2 {
            return Changes::none();
        }
        art.lines.push(Line2d { id: Id::new("s"), color: pickers::wheel([0.0, 0.0, 0.0, 1.0]), points, pencil: None, extra: vec![] });
        Changes::draw("Draw line", art)
    }
}
