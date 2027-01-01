//! The built-in nodes. They use only the public node API.

use studio_api::{Description};
use studio_api::Area;
use studio_api::node::{Setting, Eval, MapResult, GpuType, GpuValue, NodeType, Role, Socket, ValueType};

pub fn all() -> Vec<Box<dyn NodeType>> {
    let mut all: Vec<Box<dyn NodeType>> =
        vec![Box::new(crate::drawing::BrushNode), Box::new(crate::drawing::Fill::default()), Box::new(crate::drawing::DrawingPeg), Box::new(Composite), Box::new(crate::moving::Transform), Box::new(Opacity)];
    all.push(Box::new(crate::drawon::DrawOn));
    all.push(Box::new(crate::lipsync::LipSync));
    all.extend(crate::pictures::all());
    all.extend(crate::effects::all());
    all.extend(crate::pegs::all());
    all.push(Box::new(crate::path::PathPeg));
    all.extend(crate::moving::all());
    all.push(Box::new(crate::hold::Hold));
    all.extend(crate::values::all());
    all
}

/// Puts its inputs on top of each other, front to back.
struct Composite;
impl NodeType for Composite {
    fn describe(&self) -> Description {
        Description {
            label: "Composite".into(),
            group: "Composite".into(),
            about: "Puts several pictures on top of each other".into(),
            // In a drawing, its pegs go through here together with the picture. They need
            // no work, since what uses one finds its place itself: see `Walker::peg`.
            inputs: const { &[Socket::new(studio_model::commands::PEGS, "Pegs", ValueType::Pegs)] }.into(),
            outputs: const { &[Socket::new(studio_model::commands::PEGS, "Pegs", ValueType::Pegs)] }.into(),
            settings: const { &[Setting::switch("flatten", "Flatten", false).hidden()] }.into(),
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return input_image(p, ctx); }".into(),
            ..Description::new(studio_model::commands::COMPOSITE, Role::Composite)
        }
    }
    fn evaluate(&self, _eval: &Eval) -> Vec<GpuValue> {
        vec![]
    }
    fn area(&self, _values: &[GpuValue], input: Area) -> Area {
        input
    }
    fn to_input(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
    fn to_output(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
}

struct Opacity;
impl NodeType for Opacity {
    fn describe(&self) -> Description {
        // Fading layers one by one would let back layers show through front ones.
        Description {
            label: "Opacity".into(),
            group: "Filter".into(),
            about: "Fades everything in or out".into(),
            settings: const { &[Setting::slider("opacity", "Opacity", 1.0, 0.0, 1.0)] }.into(),
            params: vec![("opacity", GpuType::Float)].into(),
            kernel: "
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    return input_image(p, ctx) * params.opacity;
}".into(),
            ..Description::new("core.opacity", Role::Flatten)
        }
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        vec![GpuValue::Float(eval.number("opacity", 1.0).clamp(0.0, 1.0))]
    }
    fn area(&self, _values: &[GpuValue], input: Area) -> Area {
        input
    }
    fn to_input(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
    fn to_output(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
}
