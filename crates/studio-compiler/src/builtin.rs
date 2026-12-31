//! The built-in nodes. They use only the public node API.

use crate::affine;
use crate::area::Area;
use crate::node::{Changes, Drag, Handle, Look, Overlay, Setting, Eval, MapResult, GpuType, GpuValue, NodeType, Role, Socket, ValueType};

pub fn all() -> Vec<Box<dyn NodeType>> {
    let mut all: Vec<Box<dyn NodeType>> =
        vec![Box::new(crate::drawing::BrushNode), Box::new(crate::drawing::Sketch), Box::new(crate::drawing::Fill::default()), Box::new(crate::drawing::DrawingPeg), Box::new(Composite), Box::new(Transform), Box::new(Opacity)];
    all.push(Box::new(crate::drawon::DrawOn));
    all.push(Box::new(crate::lipsync::LipSync));
    all.extend(crate::pictures::all());
    all.extend(crate::effects::all());
    all.extend(crate::pegs::all());
    all.push(Box::new(crate::path::PathPeg));
    all.extend(crate::values::all());
    all
}

/// Scales, then rotates, around `pivotX`/`pivotY`, then moves by `x`/`y`.
/// Rotation is in degrees, clockwise on screen because y points down.
struct Transform;

/// How far the handles are from the pivot.
const TURN: f32 = 90.0;
const SIZE: f32 = 50.0;

/// Where the pivot shows, and which way the turned axes go.
fn axes(eval: &Eval) -> ([f32; 2], [[f32; 2]; 2]) {
    let center = [("pivotX", "x"), ("pivotY", "y")].map(|(pivot, moved)| eval.number(pivot, 0.0) + eval.number(moved, 0.0));
    let (sin, cos) = eval.number("rotation", 0.0).to_radians().sin_cos();
    (center, [[cos, sin], [-sin, cos]])
}

impl NodeType for Transform {
    fn id(&self) -> &str {
        "core.transform"
    }
    fn label(&self) -> &str {
        "Transform"
    }
    fn group(&self) -> &str {
        "Transform"
    }
    fn settings(&self) -> &[Setting] {
        const {
            &[
                Setting::number("x", "Move X", 0.0, 1.0),
                Setting::number("y", "Move Y", 0.0, 1.0),
                Setting::number("rotation", "Rotation", 0.0, 0.25),
                Setting::number("scaleX", "Scale X", 1.0, 0.005),
                Setting::number("scaleY", "Scale Y", 1.0, 0.005),
                Setting::number("pivotX", "Pivot X", 0.0, 1.0),
                Setting::number("pivotY", "Pivot Y", 0.0, 1.0),
            ]
        }
    }
    fn starting(&self, page: [f32; 2], _frame: i32) -> Vec<(&'static str, f32)> {
        vec![("pivotX", page[0] / 2.0), ("pivotY", page[1] / 2.0)]
    }
    fn overlay(&self, eval: &Eval) -> Overlay {
        let (center, [x, y]) = axes(eval);
        let scale = [eval.number("scaleX", 1.0), eval.number("scaleY", 1.0)];
        let arm = |a: f32, b: f32| [0, 1].map(|i| center[i] + (x[i] * a + y[i] * b) * eval.unit);
        let handle = |id, at, look, label: &'static str| Handle { from: Some(center), ..Handle::new(id, at, look, label) };
        let handles = vec![
            Handle { from: None, ..handle(0, center, Look::Move, "Move. Ctrl moves the pivot instead") },
            handle(1, arm(0.0, -TURN), Look::Turn, "Rotate. Shift goes in steps of 15 degrees"),
            handle(2, arm(SIZE * scale[0], SIZE * scale[1]), Look::Resize, "Scale. Shift keeps the proportions"),
        ];
        Overlay { lines: vec![], handles }
    }
    fn drag(&self, eval: &Eval, drag: &Drag) -> Changes {
        let (center, [x, y]) = axes(eval);
        let pivot = [eval.number("pivotX", 0.0), eval.number("pivotY", 0.0)];
        let d = [drag.to[0] - center[0], drag.to[1] - center[1]];
        let values = match drag.handle {
            // The picture stays where it is, and the point it turns around moves.
            0 if drag.ctrl => match self.to_input(&self.evaluate(eval), drag.to) {
                MapResult::Point(p) => {
                    vec![("pivotX", p[0]), ("pivotY", p[1]), ("x", drag.to[0] - p[0]), ("y", drag.to[1] - p[1])]
                }
                _ => vec![],
            },
            0 => vec![("x", drag.to[0] - pivot[0]), ("y", drag.to[1] - pivot[1])],
            1 => {
                let old = eval.number("rotation", 0.0);
                let new = d[0].atan2(-d[1]).to_degrees();
                // The nearest one, so that it can go round several times.
                let turned = old + (new - old + 180.0).rem_euclid(360.0) - 180.0;
                vec![("rotation", if drag.shift { (turned / 15.0).round() * 15.0 } else { turned })]
            }
            _ => {
                let along = |axis: [f32; 2]| (d[0] * axis[0] + d[1] * axis[1]) / (SIZE * eval.unit);
                let (sx, sy) = (along(x), along(y));
                if drag.shift {
                    let old = [eval.number("scaleX", 1.0), eval.number("scaleY", 1.0)];
                    let by = (sx * old[0] + sy * old[1]) / (old[0] * old[0] + old[1] * old[1]);
                    if by.is_finite() { vec![("scaleX", old[0] * by), ("scaleY", old[1] * by)] } else { vec![] }
                } else {
                    vec![("scaleX", sx), ("scaleY", sy)]
                }
            }
        };
        Changes::numbers(values)
    }
    fn role(&self) -> Role {
        Role::PerLayer
    }
    fn params(&self) -> &[(&str, GpuType)] {
        affine::PARAMS
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let pivot = [eval.number("pivotX", 0.0), eval.number("pivotY", 0.0)];
        let moved = [pivot[0] + eval.number("x", 0.0), pivot[1] + eval.number("y", 0.0)];
        let (sin, cos) = eval.number("rotation", 0.0).to_radians().sin_cos();
        let (sx, sy) = (eval.number("scaleX", 1.0), eval.number("scaleY", 1.0));
        affine::values([cos / sx, sin / sx, -sin / sy, cos / sy], pivot, moved)
    }
    fn area(&self, values: &[GpuValue], input: Area) -> Area {
        affine::area(values, input)
    }
    fn to_input(&self, values: &[GpuValue], point: [f32; 2]) -> MapResult {
        affine::to_input(values, point)
    }
    fn to_output(&self, values: &[GpuValue], point: [f32; 2]) -> MapResult {
        affine::to_output(values, point)
    }
    fn kernel(&self) -> &str {
        affine::KERNEL
    }
}

/// Puts its inputs on top of each other, front to back.
struct Composite;
impl NodeType for Composite {
    fn id(&self) -> &str {
        studio_model::commands::COMPOSITE
    }
    fn label(&self) -> &str {
        "Composite"
    }
    fn group(&self) -> &str {
        "Composite"
    }
    fn settings(&self) -> &[Setting] {
        const { &[Setting::switch("flatten", "Flatten", false).hidden()] }
    }
    // In a drawing, its pegs go through here together with the picture. They need
    // no work, since what uses one finds its place itself: see `Walker::peg`.
    fn inputs(&self) -> &[Socket] {
        const { &[Socket::new(studio_model::commands::PEGS, "Pegs", ValueType::Pegs)] }
    }
    fn outputs(&self) -> &[Socket] {
        const { &[Socket::new(studio_model::commands::PEGS, "Pegs", ValueType::Pegs)] }
    }
    fn role(&self) -> Role {
        Role::Composite
    }
    fn params(&self) -> &[(&str, GpuType)] {
        &[]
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
    fn kernel(&self) -> &str {
        "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return input_image(p, ctx); }"
    }
}

struct Opacity;
impl NodeType for Opacity {
    fn id(&self) -> &str {
        "core.opacity"
    }
    fn label(&self) -> &str {
        "Opacity"
    }
    fn group(&self) -> &str {
        "Filter"
    }
    fn settings(&self) -> &[Setting] {
        const { &[Setting::slider("opacity", "Opacity", 1.0, 0.0, 1.0)] }
    }
    fn role(&self) -> Role {
        // Fading layers one by one would let back layers show through front ones.
        Role::Flatten
    }
    fn params(&self) -> &[(&str, GpuType)] {
        &[("opacity", GpuType::Float)]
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
    fn kernel(&self) -> &str {
        "
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    return input_image(p, ctx) * params.opacity;
}"
    }
}
