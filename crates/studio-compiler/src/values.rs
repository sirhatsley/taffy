//! Nodes that make values and work with them, and a source with a color.

use crate::area::Area;
use crate::node::{Data, Eval, GpuType, GpuValue, NodeType, Role, Setting, Socket, ValueType};

pub fn all() -> Vec<Box<dyn NodeType>> {
    vec![
        Box::new(SolidColor),
        Box::new(Number),
        Box::new(Point),
        Box::new(ColorValue),
        Box::new(Time),
        Box::new(Math),
        Box::new(MixColors),
        Box::new(SplitPoint),
        Box::new(Measure),
    ]
}

/// The parts that are the same for every node that only makes values.
macro_rules! value_node {
    ($id:literal, $label:literal, $group:literal) => {
        fn id(&self) -> &str {
            $id
        }
        fn label(&self) -> &str {
            $label
        }
        fn group(&self) -> &str {
            $group
        }
        fn role(&self) -> Role {
            Role::Value
        }
    };
}

const X: Setting = Setting::number("x", "X", 0.0, 1.0);
const Y: Setting = Setting::number("y", "Y", 0.0, 1.0);

struct Number;
impl NodeType for Number {
    value_node!("core.number", "Number", "Values");
    fn settings(&self) -> &[Setting] {
        const { &[Setting::number("value", "Value", 0.0, 0.1)] }
    }
    fn outputs(&self) -> &[Socket] {
        const { &[Socket::new("number", "Number", ValueType::Number)] }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        Some(Data::Number(eval.number("value", 0.0)))
    }
}

/// Also makes a point from two numbers, since its settings can be connected.
struct Point;
impl NodeType for Point {
    value_node!("core.point", "Point", "Values");
    fn settings(&self) -> &[Setting] {
        const { &[X, Y] }
    }
    fn outputs(&self) -> &[Socket] {
        const { &[Socket::new("point", "Point", ValueType::Point)] }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        Some(Data::Point([eval.number("x", 0.0), eval.number("y", 0.0)]))
    }
}

const WHITE: [f32; 4] = [1.0; 4];

struct ColorValue;
impl NodeType for ColorValue {
    value_node!("core.color", "Color", "Values");
    fn settings(&self) -> &[Setting] {
        const { &[Setting::color("color", "Color", WHITE)] }
    }
    fn outputs(&self) -> &[Socket] {
        const { &[Socket::new("value", "Color", ValueType::Color)] }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        Some(Data::Color(eval.color("color", WHITE)))
    }
}

struct Time;
impl NodeType for Time {
    value_node!("core.time", "Time", "Values");
    fn outputs(&self) -> &[Socket] {
        const { &[Socket::new("frame", "Frame", ValueType::Number)] }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        Some(Data::Number((eval.frame + 1) as f32))
    }
}

struct Math;
const DOES: &[&str] = &["Add", "Subtract", "Multiply", "Divide", "Lowest", "Highest", "Remainder", "Sine", "Round"];

impl NodeType for Math {
    value_node!("core.math", "Math", "Math");
    fn settings(&self) -> &[Setting] {
        const { &[Setting::choice("does", "Does", DOES), Setting::number("a", "A", 0.0, 0.1), Setting::number("b", "B", 0.0, 0.1)] }
    }
    fn outputs(&self) -> &[Socket] {
        const { &[Socket::new("result", "Result", ValueType::Number)] }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        let (a, b) = (eval.number("a", 0.0), eval.number("b", 0.0));
        // A result that isn't a number counts as none.
        Some(Data::Number(match DOES[eval.choice("does", DOES)] {
            "Subtract" => a - b,
            "Multiply" => a * b,
            "Divide" => a / b,
            "Lowest" => a.min(b),
            "Highest" => a.max(b),
            "Remainder" => a.rem_euclid(b),
            "Sine" => a.to_radians().sin(),
            "Round" => a.round(),
            _ => a + b,
        }))
    }
}

struct MixColors;
impl NodeType for MixColors {
    value_node!("core.mixColors", "Mix colors", "Math");
    fn settings(&self) -> &[Setting] {
        const {
            &[
                Setting::color("first", "First", [0.0, 0.0, 0.0, 1.0]),
                Setting::color("second", "Second", WHITE),
                Setting::slider("amount", "Amount", 0.5, 0.0, 1.0),
            ]
        }
    }
    fn outputs(&self) -> &[Socket] {
        const { &[Socket::new("color", "Color", ValueType::Color)] }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        let (a, b) = (eval.color("first", [0.0, 0.0, 0.0, 1.0]), eval.color("second", WHITE));
        let t = eval.number("amount", 0.5).clamp(0.0, 1.0);
        Some(Data::Color(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)))
    }
}

struct SplitPoint;
impl NodeType for SplitPoint {
    value_node!("core.splitPoint", "Split point", "Math");
    fn inputs(&self) -> &[Socket] {
        const { &[Socket::new("point", "Point", ValueType::Point)] }
    }
    fn outputs(&self) -> &[Socket] {
        const { &[Socket::new("x", "X", ValueType::Number), Socket::new("y", "Y", ValueType::Number)] }
    }
    fn output(&self, eval: &Eval, name: &str) -> Option<Data> {
        let [x, y] = eval.point("point")?;
        Some(Data::Number(if name == "x" { x } else { y }))
    }
}

/// How far apart two points are, and in which direction.
struct Measure;
impl NodeType for Measure {
    value_node!("core.measure", "Measure", "Math");
    fn inputs(&self) -> &[Socket] {
        const { &[Socket::new("from", "From", ValueType::Point), Socket::new("to", "To", ValueType::Point)] }
    }
    fn outputs(&self) -> &[Socket] {
        const { &[Socket::new("distance", "Distance", ValueType::Number), Socket::new("angle", "Angle", ValueType::Number)] }
    }
    fn output(&self, eval: &Eval, name: &str) -> Option<Data> {
        let (a, b) = (eval.point("from")?, eval.point("to")?);
        let (x, y) = (b[0] - a[0], b[1] - a[1]);
        Some(Data::Number(if name == "distance" { x.hypot(y) } else { y.atan2(x).to_degrees() }))
    }
}

/// One color everywhere, for backgrounds.
struct SolidColor;
impl NodeType for SolidColor {
    fn id(&self) -> &str {
        "core.solid"
    }
    fn label(&self) -> &str {
        "Solid color"
    }
    fn group(&self) -> &str {
        "Generate"
    }
    fn role(&self) -> Role {
        Role::Source
    }
    fn settings(&self) -> &[Setting] {
        const { &[Setting::color("color", "Color", WHITE)] }
    }
    fn params(&self) -> &[(&str, GpuType)] {
        &[("color", GpuType::Vec4)]
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let [r, g, b, a] = eval.color("color", WHITE);
        let a = a.clamp(0.0, 1.0);
        vec![GpuValue::Vec4([r * a, g * a, b * a, a])]
    }
    fn area(&self, _values: &[GpuValue], _input: Area) -> Area {
        Area::EVERYWHERE
    }
    fn kernel(&self) -> &str {
        "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return params.color; }"
    }
}
