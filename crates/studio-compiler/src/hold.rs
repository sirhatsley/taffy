//! Hold: animating on twos, threes and so on.

use crate::area::Area;
use crate::node::{Eval, GpuType, GpuValue, MapResult, Marks, NodeType, Role, Setting};
use studio_model::commands::{HOLD, HOLD_FOR};

const MARKS: Marks = Marks { names: &[(1.0, "On ones"), (2.0, "On twos"), (3.0, "On threes"), (4.0, "On fours")], other: "On #s", steps: true };

/// Keeps each picture for some frames. It asks its input for the frame that it
/// holds, so what is before it can't tell that it is there.
pub struct Hold;

impl NodeType for Hold {
    fn id(&self) -> &str {
        HOLD
    }
    fn label(&self) -> &str {
        "Hold"
    }
    fn group(&self) -> &str {
        "Time"
    }
    fn about(&self) -> &str {
        "Shows each picture for several frames, such as two for animating on twos. Its markers on the timeline change for how many"
    }
    fn role(&self) -> Role {
        Role::Retime
    }
    fn settings(&self) -> &[Setting] {
        const {
            &[Setting::count(HOLD_FOR, "Hold for", 1.0, 1.0, 1000.0)
                .marked(MARKS)
                .hint("For how many frames each picture stays: 1 is on ones, 2 is on twos. A marker changes it from its frame on, up to the next marker")]
        }
    }
    fn starting_markers(&self) -> &[(&str, f32)] {
        &[(HOLD_FOR, 2.0)]
    }
    fn input_frame(&self, eval: &Eval) -> i32 {
        let step = eval.number(HOLD_FOR, 1.0).round().clamp(1.0, 1000.0) as i32;
        // A marker is always a new picture.
        eval.frame.saturating_sub(eval.frame.saturating_sub(eval.marked_since(HOLD_FOR)).rem_euclid(step))
    }
    fn params(&self) -> &[(&str, GpuType)] {
        &[("time", GpuType::Float)]
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        vec![GpuValue::Float(self.input_frame(eval) as f32)]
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
    // What moves by itself in a shader has to stand still, too.
    fn kernel(&self) -> &str {
        "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
            var held = ctx;
            held.time = params.time;
            return input_image(p, held);
        }"
    }
}
