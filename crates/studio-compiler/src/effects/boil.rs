use crate::{Area, Eval, GpuType, GpuValue, MapResult, NodeType, Role, Setting};

/// Makes lines look as if they were traced again every few frames. It moves
/// everything a little, by an amount that changes smoothly from place to place.
/// Put it after the stroke node of a drawing to leave the fills alone.
pub struct LineBoil;

impl NodeType for LineBoil {
    fn id(&self) -> &str {
        "core.boil"
    }
    fn label(&self) -> &str {
        "Line boil"
    }
    fn group(&self) -> &str {
        "Deform"
    }
    fn settings(&self) -> &[Setting] {
        const {
            &[
                Setting::slider("amount", "Amount", 4.0, 0.0, 40.0),
                Setting::slider("size", "Wave size", 60.0, 5.0, 400.0),
                Setting::count("hold", "Hold frames", 2.0, 1.0, 24.0),
                Setting::count("variations", "Variations", 4.0, 2.0, 100.0),
                Setting::count("seed", "Seed", 0.0, 0.0, 1000.0),
            ]
        }
    }
    fn role(&self) -> Role {
        Role::PerLayer
    }
    fn params(&self) -> &[(&str, GpuType)] {
        &[("amount", GpuType::Float), ("size", GpuType::Float), ("step", GpuType::Float)]
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let whole = |name, default: f32, least: f32| eval.number(name, default).round().max(least);
        // The same few versions come round again, like a cycle of traced drawings.
        let step = (eval.time / whole("hold", 2.0, 1.0)).floor().rem_euclid(whole("variations", 4.0, 1.0));
        let amount = eval.number("amount", 4.0).max(0.0);
        let step = step + 101.0 * whole("seed", 0.0, 0.0);
        vec![GpuValue::Float(amount), GpuValue::Float(eval.number("size", 60.0).max(0.01)), GpuValue::Float(step)]
    }
    fn area(&self, values: &[GpuValue], input: Area) -> Area {
        match values {
            [GpuValue::Float(amount), ..] => input.grown(*amount),
            _ => Area::EVERYWHERE,
        }
    }
    // Undoing the wobble here would draw it into the strokes, where it would
    // stay on every other frame.
    fn to_input(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
    fn to_output(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
    fn kernel(&self) -> &str {
        "
// Two numbers from -1 to 1 for each corner of a grid.
fn corner(x: i32, y: i32, step: i32) -> vec2f {
    var h = vec2u(u32(x) * 1597334677u ^ u32(step) * 2798796415u, u32(y) * 3812015801u ^ u32(step) * 1979697957u);
    h.x += h.y * 1664525u;
    h.y += h.x * 1664525u;
    h ^= h >> vec2u(16u);
    h.x += h.y * 1664525u;
    h.y += h.x * 1664525u;
    h ^= h >> vec2u(16u);
    return vec2f(h >> vec2u(8u)) / 8388608.0 - 1.0;
}
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    let q = p / params.size;
    let cell = floor(q);
    let f = q - cell;
    let t = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let x = i32(cell.x);
    let y = i32(cell.y);
    let s = i32(params.step);
    let top = mix(corner(x, y, s), corner(x + 1, y, s), t.x);
    let bottom = mix(corner(x, y + 1, s), corner(x + 1, y + 1, s), t.x);
    return input_image(p + params.amount * mix(top, bottom, t.y), ctx);
}"
    }
}
