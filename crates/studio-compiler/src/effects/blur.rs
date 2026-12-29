use crate::{Area, Eval, GpuType, GpuValue, MapResult, NodeType, Role, Setting};

/// Softens its input. Each sample of the picture averages a few points around
/// it, spread out like a bell curve and turned differently for each pixel. More
/// samples make it smoother, so a still picture ends up clean while playback
/// keeps up, with a little grain.
pub struct FastBlur;

/// How far the outermost points are, compared with the radius.
const REACH: f32 = 1.75;

impl NodeType for FastBlur {
    fn id(&self) -> &str {
        "core.blur"
    }
    fn label(&self) -> &str {
        "Fast blur"
    }
    fn group(&self) -> &str {
        "Filter"
    }
    fn settings(&self) -> &[Setting] {
        const {
            &[
                Setting::slider("radius", "Radius", 20.0, 0.0, 100.0),
                Setting::count("quality", "Quality", 12.0, 4.0, 64.0),
            ]
        }
    }
    fn role(&self) -> Role {
        // Blurring layers one by one would let back layers show through at the
        // edges between them.
        Role::Flatten
    }
    fn params(&self) -> &[(&str, GpuType)] {
        &[("radius", GpuType::Float), ("count", GpuType::Float)]
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let radius = eval.number("radius", 20.0).max(0.0);
        let count = eval.number("quality", 12.0).round().clamp(4.0, 64.0);
        // Without a blur, one point is enough.
        vec![GpuValue::Float(radius), GpuValue::Float(if radius > 0.0 { count } else { 1.0 })]
    }
    fn area(&self, values: &[GpuValue], input: Area) -> Area {
        match values {
            [GpuValue::Float(radius), ..] => input.grown(radius * REACH),
            _ => Area::EVERYWHERE,
        }
    }
    // Tools work on the sharp drawing underneath.
    fn to_input(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
    fn to_output(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
    fn kernel(&self) -> &str {
        "
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    let shift = random(ctx, 1u);
    let count = u32(params.count);
    var sum = vec4f(0.0);
    for (var i = 0u; i < count; i++) {
        // How much of the bell curve is inside this distance.
        let inside = (f32(i) + shift.x) / params.count;
        let distance = min(sqrt(-0.5 * log(max(1.0 - inside, 1e-4))), 1.75) * params.radius;
        let angle = f32(i) * 2.3999632 + shift.y * 6.2831853;
        sum += input_image(p + distance * vec2f(cos(angle), sin(angle)), ctx);
    }
    return sum / params.count;
}"
    }
}
