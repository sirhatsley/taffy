//! Rough drawing to work from. It is part of the drawing, but only shows in the
//! editor.

use super::brushes::PRESETS;
use super::select;
use super::stroke::{self, BRUSH, BrushNode, On, tools};
use super::*;
use crate::node::{ToolPreset, ViewOption};
use studio_model::TIMING;

/// The rough strokes of a drawing. They show on the same frames as its other
/// strokes, and are drawn with the same brushes.
pub struct Sketch;

/// The brush to start with.
const PENCIL: &str = "Sketch pencil";
pub const BLUE: [f32; 4] = [0.03, 0.17, 0.65, 1.0];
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
        const { &[Socket::new(TIMING, "Timing", ValueType::Timing)] }
    }
    fn settings(&self) -> &[Setting] {
        &[OPACITY]
    }

    fn tools(&self) -> &[Tool] {
        tools!('S', "Sketch", "Sketch with any brush, which is a pencil at first. Hold Shift for a straight line", icons::PENCIL, BLUE)
    }
    fn first_tool(&self, _eval: &Eval) -> Option<&'static str> {
        Some(BRUSH)
    }
    fn tool_starting(&self, _colors: &Swatches) -> Object {
        let pencil = PRESETS.iter().find(|p| p.name == PENCIL).expect("it is one of them");
        let mut values: Object = pencil.values.iter().map(|(name, v)| (name.to_string(), v.value())).collect();
        values.push(("color".into(), pickers::wheel(BLUE).write()));
        values
    }
    fn presets(&self) -> &[ToolPreset] {
        PRESETS
    }
    fn sample(&self, tool: &str, values: &Object, ink: [u8; 3], size: [usize; 2]) -> Option<Vec<[u8; 4]>> {
        BrushNode.sample(tool, values, ink, size)
    }
    fn gesture(&self, eval: &Eval) -> Option<Box<dyn Gesture>> {
        // Without this, lines would seem to disappear.
        if eval.shows(&SHOW) { stroke::gesture(On::Sketch, eval) } else { None }
    }
    fn pointer(&self, eval: &Eval, pointer: &Pointer) -> Changes {
        if eval.shows(&SHOW) {
            return stroke::pointer(On::Sketch, eval, pointer);
        }
        if eval.tool.is_some() && matches!(pointer.action, Action::Press | Action::DoublePress) {
            return Changes::say("Sketches are hidden. Turn on \"Sketches\" in the View menu to work on them");
        }
        Changes::none()
    }
    fn overlay(&self, eval: &Eval) -> Overlay {
        if eval.shows(&SHOW) { stroke::overlay(On::Sketch, eval) } else { Overlay::default() }
    }
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        if eval.shows(&SHOW) { select::fields(On::Sketch, eval) } else { vec![] }
    }
    fn field(&self, eval: &Eval, id: &str, _input: &FieldInput) -> Changes {
        select::field(On::Sketch, eval, id)
    }

    fn copy(&self, eval: &Eval) -> Option<Value> {
        eval.art().filter(|a| !a.sketches.is_empty())?;
        Some(On::Sketch.only(select::parted(On::Sketch, eval).0).write())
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
        art.sketches = select::parted(On::Sketch, eval).1;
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
    return params.opacity * strokes_color(params.shapes, p, ctx);
}"
    }
}
