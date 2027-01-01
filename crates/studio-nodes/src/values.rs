//! Nodes that make values and work with them, and a source with a color.

use studio_api::{Description};
use studio_api::Area;
use studio_api::node::{Data, Eval, GpuType, GpuValue, NodeType, Role, Setting, Socket, ValueType};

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

const X: Setting = Setting::number("x", "X", 0.0, 1.0);
const Y: Setting = Setting::number("y", "Y", 0.0, 1.0);

struct Number;
impl NodeType for Number {
    fn describe(&self) -> Description {
        Description {
            label: "Number".into(),
            group: "Values".into(),
            about: "A number that several settings can share".into(),
            outputs: const { &[Socket::new("number", "Number", ValueType::Number)] }.into(),
            settings: const { &[Setting::number("value", "Value", 0.0, 0.1)] }.into(),
            ..Description::new("core.number", Role::Value)
        }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        Some(Data::Number(eval.number("value", 0.0)))
    }
}

/// Also makes a point from two numbers, since its settings can be connected.
struct Point;
impl NodeType for Point {
    fn describe(&self) -> Description {
        Description {
            label: "Point".into(),
            group: "Values".into(),
            about: "A place, from two numbers".into(),
            outputs: const { &[Socket::new("point", "Point", ValueType::Point)] }.into(),
            settings: const { &[X, Y] }.into(),
            ..Description::new("core.point", Role::Value)
        }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        Some(Data::Point([eval.number("x", 0.0), eval.number("y", 0.0)]))
    }
}

const WHITE: [f32; 4] = [1.0; 4];

struct ColorValue;
impl NodeType for ColorValue {
    fn describe(&self) -> Description {
        Description {
            label: "Color".into(),
            group: "Values".into(),
            about: "A color that several settings can share".into(),
            outputs: const { &[Socket::new("value", "Color", ValueType::Color)] }.into(),
            settings: const { &[Setting::color("color", "Color", WHITE)] }.into(),
            ..Description::new("core.color", Role::Value)
        }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        Some(Data::Color(eval.color("color", WHITE)))
    }
}

struct Time;
impl NodeType for Time {
    fn describe(&self) -> Description {
        Description {
            label: "Time".into(),
            group: "Values".into(),
            about: "The number of the frame".into(),
            outputs: const { &[Socket::new("frame", "Frame", ValueType::Number)] }.into(),
            ..Description::new("core.time", Role::Value)
        }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        Some(Data::Number((eval.frame + 1) as f32))
    }
}

struct Math;
const DOES: &[&str] = &["Add", "Subtract", "Multiply", "Divide", "Lowest", "Highest", "Remainder", "Sine", "Round"];

impl NodeType for Math {
    fn describe(&self) -> Description {
        Description {
            label: "Math".into(),
            group: "Math".into(),
            about: "Calculates with two numbers".into(),
            outputs: const { &[Socket::new("result", "Result", ValueType::Number)] }.into(),
            settings: const { &[Setting::choice("does", "Does", DOES), Setting::number("a", "A", 0.0, 0.1), Setting::number("b", "B", 0.0, 0.1)] }.into(),
            ..Description::new("core.math", Role::Value)
        }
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
    fn describe(&self) -> Description {
        Description {
            label: "Mix colors".into(),
            group: "Math".into(),
            about: "A color between two others".into(),
            outputs: const { &[Socket::new("color", "Color", ValueType::Color)] }.into(),
            settings: const {
                &[
                    Setting::color("first", "First", [0.0, 0.0, 0.0, 1.0]),
                    Setting::color("second", "Second", WHITE),
                    Setting::slider("amount", "Amount", 0.5, 0.0, 1.0),
                ]
            }.into(),
            ..Description::new("core.mixColors", Role::Value)
        }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        let (a, b) = (eval.color("first", [0.0, 0.0, 0.0, 1.0]), eval.color("second", WHITE));
        let t = eval.number("amount", 0.5).clamp(0.0, 1.0);
        Some(Data::Color(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)))
    }
}

struct SplitPoint;
impl NodeType for SplitPoint {
    fn describe(&self) -> Description {
        Description {
            label: "Split point".into(),
            group: "Math".into(),
            about: "The two numbers of a place".into(),
            inputs: const { &[Socket::new("point", "Point", ValueType::Point)] }.into(),
            outputs: const { &[Socket::new("x", "X", ValueType::Number), Socket::new("y", "Y", ValueType::Number)] }.into(),
            ..Description::new("core.splitPoint", Role::Value)
        }
    }
    fn output(&self, eval: &Eval, name: &str) -> Option<Data> {
        let [x, y] = eval.point("point")?;
        Some(Data::Number(if name == "x" { x } else { y }))
    }
}

/// How far apart two points are, and in which direction.
struct Measure;
impl NodeType for Measure {
    fn describe(&self) -> Description {
        Description {
            label: "Measure".into(),
            group: "Math".into(),
            about: "How far apart two places are, and in which direction".into(),
            inputs: const { &[Socket::new("from", "From", ValueType::Point), Socket::new("to", "To", ValueType::Point)] }.into(),
            outputs: const { &[Socket::new("distance", "Distance", ValueType::Number), Socket::new("angle", "Angle", ValueType::Number)] }.into(),
            ..Description::new("core.measure", Role::Value)
        }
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
    fn describe(&self) -> Description {
        Description {
            label: "Solid color".into(),
            group: "Generate".into(),
            about: "One color everywhere, for backgrounds".into(),
            settings: const { &[Setting::color("color", "Color", WHITE)] }.into(),
            params: vec![("color", GpuType::Vec4)].into(),
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return params.color; }".into(),
            ..Description::new("core.solid", Role::Source)
        }
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let [r, g, b, a] = eval.color("color", WHITE);
        let a = a.clamp(0.0, 1.0);
        vec![GpuValue::Vec4([r * a, g * a, b * a, a])]
    }
    fn area(&self, _values: &[GpuValue], _input: Area) -> Area {
        Area::EVERYWHERE
    }
}
