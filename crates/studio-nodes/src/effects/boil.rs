use studio_api::{Description};
use studio_api::{Area, Eval, GpuType, GpuValue, MapResult, NodeType, Role, Setting};

/// Makes lines look as if they were traced again every few frames. It moves
/// everything a little, by an amount that changes smoothly from place to place.
/// The texture of brushes changes along with it, since a new drawing never has
/// the same grain.
/// Put it after the Brush node of a drawing to leave the fills alone.
pub struct LineBoil;

/// How far the texture moves at most, in bumps of the grain. That is enough for
/// nothing to look the same.
const FAR: f32 = 8.0;

impl NodeType for LineBoil {
    fn describe(&self) -> Description {
        Description {
            label: "Line boil".into(),
            group: "Deform".into(),
            about: "Moves lines a little, differently every few frames".into(),
            settings: const {
                &[
                    Setting::slider("amount", "Amount", 4.0, 0.0, 40.0),
                    Setting::slider("size", "Wave size", 60.0, 5.0, 400.0),
                    Setting::slider("texture", "Boil texture", 100.0, 0.0, 100.0)
                        .hint("How far the grain, the rough edges and the dry spots of brushes move each time. At 0 they stay, and low values make them shimmer"),
                    Setting::count("hold", "Hold frames", 1.0, 1.0, 24.0),
                    Setting::count("variations", "Variations", 4.0, 2.0, 100.0),
                    Setting::count("seed", "Seed", 0.0, 0.0, 1000.0),
                ]
            }.into(),
            params: vec![("amount", GpuType::Float), ("size", GpuType::Float), ("step", GpuType::Float), ("moved", GpuType::Vec2)].into(),
            kernel: "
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
    var next = ctx;
    next.grain += params.moved;
    return input_image(p + params.amount * mix(top, bottom, t.y), next);
}".into(),
            ..Description::new("core.boil", Role::PerLayer)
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
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let whole = |name, default: f32, least: f32| eval.number(name, default).round().max(least);
        // The same few versions come round again, like a cycle of traced drawings.
        let step = (eval.time / whole("hold", 1.0, 1.0)).floor().rem_euclid(whole("variations", 4.0, 1.0));
        let texture = (eval.number("texture", 100.0) / 100.0).clamp(0.0, 1.0);
        let amount = eval.number("amount", 4.0).max(0.0);
        let step = step + 101.0 * whole("seed", 0.0, 0.0);
        // Each step goes in another direction, and never close to the one before.
        let away = FAR * texture * (0.6 + 0.4 * (step * 0.618_034).fract());
        let (sin, cos) = (step * 2.399_963).sin_cos();
        let moved = [away * cos, away * sin];
        vec![GpuValue::Float(amount), GpuValue::Float(eval.number("size", 60.0).max(0.01)), GpuValue::Float(step), GpuValue::Vec2(moved)]
    }
    fn area(&self, values: &[GpuValue], input: Area) -> Area {
        match values {
            [GpuValue::Float(amount), ..] => input.grown(*amount),
            _ => Area::EVERYWHERE,
        }
    }
}
