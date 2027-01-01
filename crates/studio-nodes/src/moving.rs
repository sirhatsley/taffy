//! Transformations: applying one, making one by hand, and applying one again and
//! again at certain moments.

use studio_api::{Description, Interact};
use studio_api::affine;
use studio_api::Area;
use studio_api::node::{
    Changes, Data, Drag, Eval, Field, FieldInput, FieldKind, GpuValue, Handle, Line, Look, MapResult, NodeType, Overlay, PegValue, Role,
    Setting, Socket, Style, Transformation, ValueType,
};
use crate::pegs::{REST, rest_field, rest_frame, set_rest};

pub fn all() -> Vec<Box<dyn NodeType>> {
    vec![Box::new(HandPeg), Box::new(TimedTransform), Box::new(TimingMarks)]
}

/// What Transform and Peg have in common: numbers to set, and handles for them.
const SETTINGS: &[Setting] = &[
    Setting::number("x", "Move X", 0.0, 1.0),
    Setting::number("y", "Move Y", 0.0, 1.0),
    Setting::number("rotation", "Rotation", 0.0, 0.25),
    Setting::number("scaleX", "Scale X", 1.0, 0.005),
    Setting::number("scaleY", "Scale Y", 1.0, 0.005),
    Setting::number("pivotX", "Pivot X", 0.0, 1.0),
    Setting::number("pivotY", "Pivot Y", 0.0, 1.0),
];
/// How far the handles are from the pivot.
const TURN: f32 = 90.0;
const SIZE: f32 = 50.0;

fn starting(page: [f32; 2]) -> Vec<(&'static str, f32)> {
    vec![("pivotX", page[0] / 2.0), ("pivotY", page[1] / 2.0)]
}

fn set(eval: &Eval) -> Transformation {
    let two = |x, y, default| [eval.number(x, default), eval.number(y, default)];
    Transformation { moved: two("x", "y", 0.0), angle: eval.number("rotation", 0.0), scale: two("scaleX", "scaleY", 1.0), pivot: two("pivotX", "pivotY", 0.0) }
}

/// The values for `affine::PARAMS`.
fn values(t: Transformation) -> Vec<GpuValue> {
    let (sin, cos) = t.angle.to_radians().sin_cos();
    let [sx, sy] = t.scale;
    affine::values([cos / sx, sin / sx, -sin / sy, cos / sy], t.pivot, [t.pivot[0] + t.moved[0], t.pivot[1] + t.moved[1]])
}

/// Where the pivot shows, and which way the turned axes go.
fn axes(eval: &Eval) -> ([f32; 2], [[f32; 2]; 2]) {
    let center = [("pivotX", "x"), ("pivotY", "y")].map(|(pivot, moved)| eval.number(pivot, 0.0) + eval.number(moved, 0.0));
    let (sin, cos) = eval.number("rotation", 0.0).to_radians().sin_cos();
    (center, [[cos, sin], [-sin, cos]])
}

fn overlay(eval: &Eval) -> Overlay {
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

fn drag(eval: &Eval, drag: &Drag) -> Changes {
    let (center, [x, y]) = axes(eval);
    let pivot = [eval.number("pivotX", 0.0), eval.number("pivotY", 0.0)];
    let d = [drag.to[0] - center[0], drag.to[1] - center[1]];
    let values = match drag.handle {
        // The picture stays where it is, and the point it turns around moves.
        0 if drag.ctrl => match affine::to_input(&values(set(eval)), drag.to) {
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

/// The parts of a node whose shader moves its input.
macro_rules! moves_its_input {
    () => {
        fn area(&self, values: &[GpuValue], input: Area) -> Area {
            affine::area(values, input)
        }
        fn to_input(&self, values: &[GpuValue], point: [f32; 2]) -> MapResult {
            affine::to_input(values, point)
        }
        fn to_output(&self, values: &[GpuValue], point: [f32; 2]) -> MapResult {
            affine::to_output(values, point)
        }
    };
}

/// Scales, then rotates, around `pivotX`/`pivotY`, then moves by `x`/`y`.
/// Rotation is in degrees, clockwise on screen because y points down.
pub struct Transform;

impl NodeType for Transform {
    fn describe(&self) -> Description {
        Description {
            label: "Transform".into(),
            group: "Transform".into(),
            about: "Moves, turns and scales".into(),
            settings: SETTINGS.into(),
            params: affine::PARAMS.into(),
            kernel: affine::KERNEL.into(),
            ..Description::new("core.transform", Role::PerLayer)
        }
    }
    fn starting(&self, page: [f32; 2], _frame: i32) -> Vec<(&'static str, f32)> {
        starting(page)
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        values(set(eval))
    }
    moves_its_input!();
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for Transform {
    fn overlay(&self, eval: &Eval) -> Overlay {
        overlay(eval)
    }
    fn drag(&self, eval: &Eval, to: &Drag) -> Changes {
        drag(eval, to)
    }
}

/// A transformation that is set by hand, for other nodes to use. As a peg, it is
/// where its pivot goes.
struct HandPeg;

impl NodeType for HandPeg {
    fn describe(&self) -> Description {
        Description {
            label: "Peg".into(),
            group: "Pegs".into(),
            about: "A movement, turn and scale that you set by hand, for other nodes to use".into(),
            outputs: const { &[Socket::new("transformation", "Transformation", ValueType::Transformation), Socket::new("peg", "Peg", ValueType::Peg)] }.into(),
            settings: SETTINGS.into(),
            ..Description::new(studio_model::commands::PEG, Role::Value)
        }
    }
    fn starting(&self, page: [f32; 2], _frame: i32) -> Vec<(&'static str, f32)> {
        starting(page)
    }
    fn output(&self, eval: &Eval, name: &str) -> Option<Data> {
        let t = set(eval);
        Some(match name {
            "transformation" => Data::Transformation(t),
            // A peg has one size, and none that is upside down.
            "peg" => Data::Peg(PegValue { at: axes(eval).0, angle: t.angle, scale: (t.scale[0] * t.scale[1]).abs().sqrt().max(0.001) }),
            _ => return None,
        })
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for HandPeg {
    fn overlay(&self, eval: &Eval) -> Overlay {
        let from = set(eval).pivot;
        let line = Line { points: vec![from, axes(eval).0], style: Style::Dashed };
        Overlay { lines: vec![line], ..overlay(eval) }
    }
    fn drag(&self, eval: &Eval, to: &Drag) -> Changes {
        drag(eval, to)
    }
}

/// Applies a transformation once more at each mark, or at each new drawing.
struct TimedTransform;

const WHEN: &str = "when";
const EACH: &str = "each";

impl TimedTransform {
    /// Everything that was applied up to this frame. The moves and the turns add up
    /// by themselves, so a turn doesn't bend the way that the picture goes.
    fn now(&self, eval: &Eval) -> Transformation {
        let (rest, offset) = (rest_frame(eval), eval.number("offset", 0.0).round() as i32);
        // Before the rest frame, what comes later is taken back.
        let back = eval.frame < rest;
        let (from, to) = if back { (eval.frame, rest) } else { (rest, eval.frame) };
        let at = eval.changes(WHEN, from.saturating_sub(offset), to.saturating_sub(offset));
        // What a peg with keyframes has when it is applied.
        let all: Vec<Transformation> = at.into_iter().filter_map(|f| eval.transformation_on(EACH, f.saturating_add(offset))).collect();
        let Some(first) = all.first() else { return Transformation::NONE };
        let pivot = eval.transformation_on(EACH, rest).unwrap_or(*first).pivot;
        let mut out = Transformation { pivot, ..Transformation::NONE };
        for t in &all {
            for k in 0..2 {
                out.moved[k] += t.moved[k];
                out.scale[k] *= t.scale[k];
            }
            out.angle += t.angle;
        }
        if back {
            out = Transformation { moved: out.moved.map(|n| -n), angle: -out.angle, scale: out.scale.map(|n| 1.0 / n), pivot };
        }
        let strength = (eval.number("strength", 100.0) / 100.0).clamp(0.0, 1.0);
        // Halfway to four times the size is twice the size. There is no such way to
        // the other side of nothing.
        let size = |n: f32| if n > 0.0 { n.powf(strength) } else { 1.0 + (n - 1.0) * strength };
        if strength == 0.0 {
            return Transformation::NONE;
        }
        Transformation { moved: out.moved.map(|n| n * strength), angle: out.angle * strength, scale: out.scale.map(size), pivot }
    }
}

impl NodeType for TimedTransform {
    fn describe(&self) -> Description {
        Description {
            label: "Timed Transform".into(),
            group: "Transform".into(),
            about: "Moves, turns and scales once more at each new drawing or mark".into(),
            inputs: const { &[Socket::new(WHEN, "Timing", ValueType::Marks), Socket::new(EACH, "Each time", ValueType::Transformation)] }.into(),
            settings: const {
                &[
                    Setting::slider("strength", "Strength", 100.0, 0.0, 100.0)
                        .hint("How much of the transformation is applied, as a percentage. At 0 the picture is as it was drawn"),
                    Setting::count("offset", "Offset", 0.0, -100_000.0, 100_000.0)
                        .hint("How many frames after each mark or new drawing the transformation comes. Below 0, it comes before"),
                    REST.hint("On this frame, the picture stays where it was drawn. Later marks and drawings add the transformation, and earlier ones take it back"),
                ]
            }.into(),
            params: affine::PARAMS.into(),
            kernel: affine::KERNEL.into(),
            ..Description::new(studio_model::commands::TIMED_TRANSFORM, Role::PerLayer)
        }
    }
    fn starting(&self, _page: [f32; 2], frame: i32) -> Vec<(&'static str, f32)> {
        vec![("rest", (frame + 1) as f32)]
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        values(self.now(eval))
    }
    moves_its_input!();
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for TimedTransform {
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        let note = |id: &str, label: &str, hint: &str| Field { id: id.into(), label: label.into(), hint: hint.into(), kind: FieldKind::Note };
        let mut out = rest_field(eval);
        if !eval.is_connected(WHEN) {
            out.push(note("no timing", "Connect a Timing", "The Timing of a drawing, or a Timing Marks node, says when the transformation is applied"));
        }
        if !eval.is_connected(EACH) {
            out.push(note("no peg", "Connect a Peg", "The Transformation of a Peg node says what is applied each time"));
        }
        out
    }
    fn field(&self, eval: &Eval, id: &str, input: &FieldInput) -> Changes {
        set_rest(eval, id, input)
    }
}

/// Moments that the user sets, for what needs a timing but has no drawings to follow.
/// Each one is a keyframe, so that the timeline can show, move and copy them. What
/// the keyframes have in them doesn't matter.
struct TimingMarks;

const MARKS: &str = studio_model::commands::MARKS;

impl NodeType for TimingMarks {
    fn describe(&self) -> Description {
        Description {
            label: "Timing Marks".into(),
            group: "Values".into(),
            about: "Moments that you set on the timeline, for what needs a timing without a drawing".into(),
            outputs: const { &[Socket::new(MARKS, "Marks", ValueType::Marks)] }.into(),
            settings: const { &[Setting::list(MARKS, "Mark").hint("The diamond adds or removes a mark on this frame. Drag marks on the timeline to move them")] }.into(),
            ..Description::new(studio_model::commands::TIMING_MARKS, Role::Value)
        }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        Some(eval.last_key(MARKS).map_or(Data::NO_MARK, Data::Marks))
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for TimingMarks {
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        let label = match eval.key_count(MARKS) {
            0 => "No marks yet".into(),
            1 => "1 mark".into(),
            n => format!("{n} marks"),
        };
        vec![Field { id: "count".into(), label, hint: "They have a row on the timeline, like keyframes".into(), kind: FieldKind::Note }]
    }
}
