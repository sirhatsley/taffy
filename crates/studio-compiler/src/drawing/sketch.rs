//! Rough drawing to work from. It is part of the drawing, but only shows in the
//! editor.

use super::*;
use crate::node::ViewOption;

/// The pencil strokes of a drawing. They show on the same frames as its other
/// strokes.
pub struct Sketch;

const PENCIL: &str = "pencil";
const ERASER: &str = "eraser";
const BLUE: [f32; 4] = [0.03, 0.17, 0.65, 1.0];
const SHOW: ViewOption = ViewOption {
    name: "core.sketches",
    label: "Sketches",
    hint: "Show every Sketch node. Finished pictures never have them",
    default: true,
};
const OPACITY: Setting = Setting::slider("opacity", "Opacity", 100.0, 0.0, 100.0).hint("How strongly the whole sketch shows, as a percentage");

impl NodeType for Sketch {
    fn id(&self) -> &str {
        "core.sketch"
    }
    fn label(&self) -> &str {
        "Sketch"
    }
    fn group(&self) -> &str {
        "Drawing"
    }
    fn role(&self) -> Role {
        Role::Source
    }
    fn in_drawing(&self) -> bool {
        true
    }
    fn editor_only(&self) -> bool {
        true
    }
    fn view_options(&self) -> &[ViewOption] {
        &[SHOW]
    }
    fn inputs(&self) -> &[Socket] {
        const { &[Socket::new("strokes", "Strokes", ValueType::Shapes)] }
    }
    fn settings(&self) -> &[Setting] {
        &[OPACITY]
    }

    fn tools(&self) -> &[Tool] {
        const {
            &[
                Tool {
                    key: Some('S'),
                    settings: &[
                        Setting::size("size", "Size", 5.0, 0.5, 200.0),
                        Setting::slider("opacity", "Opacity", 80.0, 0.0, 100.0).hint("How strong a line is at full pressure, as a percentage"),
                        Setting::slider("lightest", "Lightest", 5.0, 0.0, 100.0)
                            .hint("How strong the lightest touch is, as a percentage of full pressure"),
                        Setting::color("color", "Color", BLUE),
                    ],
                    size: Some("size"),
                    draws: true,
                    stays: true,
                    ..Tool::new(PENCIL, "Pencil", "Sketch. Press harder for stronger lines", icons::PENCIL)
                },
                Tool {
                    key: Some('E'),
                    settings: &[Setting::size("eraser", "Size", 30.0, 0.5, 200.0)],
                    size: Some("eraser"),
                    stays: true,
                    returns: true,
                    ..Tool::new(ERASER, "Eraser", "Erase parts of the sketch on this drawing", icons::ERASER)
                },
            ]
        }
    }
    fn first_tool(&self, _eval: &Eval) -> Option<&'static str> {
        Some(PENCIL)
    }
    fn gesture(&self, eval: &Eval) -> Option<Box<dyn Gesture>> {
        // Without this, lines would seem to disappear.
        if !eval.shows(&SHOW) {
            return None;
        }
        match eval.tool? {
            PENCIL => Some(Box::new(Sketching { points: vec![], id: Id::new("s") })),
            ERASER => {
                let radius = eval.tool_number("eraser", 30.0) / 2.0 * eval.scale;
                Some(Box::new(Erasing { eraser: Eraser::new(eval.art().map_or(&[][..], |a| &a.sketches), radius) }))
            }
            _ => None,
        }
    }
    fn pointer(&self, eval: &Eval, pointer: &Pointer) -> Changes {
        if eval.tool.is_some() && matches!(pointer.action, Action::Press | Action::DoublePress) {
            return Changes::say("Sketches are hidden. Turn on \"Sketches\" in the View menu to work on them");
        }
        Changes::none()
    }

    fn copy(&self, eval: &Eval) -> Option<Value> {
        let art = eval.art().filter(|a| !a.sketches.is_empty())?;
        Some(Art { sketches: art.sketches.clone(), ..Art::default() }.write())
    }
    fn paste(&self, eval: &Eval, value: &Value) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::say(NO_ART) };
        let new = copied(value);
        if new.sketches.is_empty() {
            return Changes::say("There is no sketch in what was copied. Select the node that it was copied from");
        }
        art.sketches.extend(new.sketches);
        Changes::draw("Paste sketch", art)
    }
    fn clear(&self, eval: &Eval) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::say(NO_ART) };
        art.sketches = vec![];
        Changes::draw("Clear sketch", art)
    }

    fn params(&self) -> &[(&str, GpuType)] {
        &[("shapes", GpuType::Shapes), ("opacity", GpuType::Float)]
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let shapes = if eval.shows(&SHOW) { eval.sketches() } else { Arc::default() };
        vec![GpuValue::Shapes(shapes), GpuValue::Float((eval.number("opacity", 100.0) / 100.0).clamp(0.0, 1.0))]
    }
    fn area(&self, values: &[GpuValue], _input: Area) -> Area {
        shapes_area(&values[..1])
    }
    fn kernel(&self) -> &str {
        "
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    return params.opacity * pencils_color(params.shapes, p);
}"
    }
}

/// A pencil stroke that is being drawn.
struct Sketching {
    points: Vec<([f32; 2], Option<f32>)>,
    id: Id,
}

impl Sketching {
    fn stroke(&self, eval: &Eval) -> Line2d {
        let tolerance = tolerance(eval);
        // The pressure is fitted as if it was a width, so that a step in opacity
        // too small to be seen doesn't need a point of its own.
        let full = 100.0 * tolerance;
        let brush = Brush::plain(full / eval.scale, eval.tool_number("lightest", 5.0) / 100.0);
        let mut points = shape(&self.points, &brush, eval.scale, tolerance);
        let opacity = eval.tool_number("opacity", 80.0) / 100.0;
        points.iter_mut().for_each(|p| p.width = (p.width / full * opacity).clamp(0.0, 1.0));
        let pencil = Some(eval.tool_number("size", 5.0) * eval.scale);
        Line2d { id: self.id.clone(), color: eval.tool_color("color", BLUE), points, pencil, brush: vec![], extra: vec![] }
    }
}

impl Gesture for Sketching {
    fn pen(&mut self, _eval: &Eval, pointer: &Pointer) {
        self.points.push((pointer.at, pointer.pressure));
    }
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
        art.sketches.push(stroke);
        Changes::draw("Sketch", art)
    }
}

struct Erasing {
    eraser: Eraser,
}

impl Erasing {
    fn art(&self, eval: &Eval) -> Option<Art> {
        Some(Art { sketches: self.eraser.strokes(), ..eval.art()?.clone() })
    }
}

impl Gesture for Erasing {
    fn pen(&mut self, _eval: &Eval, pointer: &Pointer) {
        self.eraser.move_to(pointer.at);
    }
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
            return Changes::say("Nothing was erased. This eraser only works on the sketch of the selected drawing");
        }
        self.art(eval).map_or(Changes::none(), |art| Changes::draw("Erase sketch", art))
    }
}
