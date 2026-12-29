//! Moving, turning and scaling, for the nodes that do that in different ways.
//! Each one works out where a point goes and how the axes turn, and the rest is
//! the same.

use crate::area::Area;
use crate::node::{GpuType, GpuValue, MapResult};

/// Maps output points back to input points.
pub const PARAMS: &[(&str, GpuType)] =
    &[("matrix", GpuType::Vec4), ("pivot", GpuType::Vec2), ("moved", GpuType::Vec2), ("visible", GpuType::Float)];

pub const KERNEL: &str = "
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    if (params.visible == 0.0) { return vec4f(0.0); }
    let d = p - params.moved;
    let q = vec2f(dot(params.matrix.xy, d), dot(params.matrix.zw, d));
    return input_image(params.pivot + q, ctx);
}";

/// The values for `PARAMS`. `inverse` goes from the output to the input, `pivot`
/// is a point in the input, and `moved` is where that goes.
pub fn values(inverse: [f32; 4], pivot: [f32; 2], moved: [f32; 2]) -> Vec<GpuValue> {
    // Scaling to nothing has no inverse, and shows nothing.
    let ok = inverse.iter().chain(&pivot).chain(&moved).all(|n| n.is_finite());
    vec![
        GpuValue::Vec4(if ok { inverse } else { [0.0; 4] }),
        GpuValue::Vec2(if ok { pivot } else { [0.0; 2] }),
        GpuValue::Vec2(if ok { moved } else { [0.0; 2] }),
        GpuValue::Float(if ok { 1.0 } else { 0.0 }),
    ]
}

/// Turns by an angle in degrees and scales evenly.
pub fn turned(angle: f32, scale: f32, pivot: [f32; 2], moved: [f32; 2]) -> Vec<GpuValue> {
    let (sin, cos) = angle.to_radians().sin_cos();
    values([cos / scale, sin / scale, -sin / scale, cos / scale], pivot, moved)
}

pub fn area(values: &[GpuValue], input: Area) -> Area {
    match values {
        [_, _, _, GpuValue::Float(0.0)] => Area::EMPTY,
        [GpuValue::Vec4(matrix), GpuValue::Vec2(pivot), GpuValue::Vec2(moved), _] => transformed(input, matrix, pivot, moved),
        _ => Area::EVERYWHERE,
    }
}

pub fn to_input(values: &[GpuValue], point: [f32; 2]) -> MapResult {
    match values {
        [_, _, _, GpuValue::Float(0.0)] => MapResult::Outside,
        [GpuValue::Vec4([a, b, c, d]), GpuValue::Vec2(pivot), GpuValue::Vec2(moved), _] => {
            let [x, y] = [point[0] - moved[0], point[1] - moved[1]];
            MapResult::Point([pivot[0] + a * x + b * y, pivot[1] + c * x + d * y])
        }
        _ => MapResult::Unsupported,
    }
}

pub fn to_output(values: &[GpuValue], point: [f32; 2]) -> MapResult {
    match values {
        [_, _, _, GpuValue::Float(0.0)] => MapResult::Outside,
        [GpuValue::Vec4([a, b, c, d]), GpuValue::Vec2(pivot), GpuValue::Vec2(moved), _] => {
            let [x, y] = [point[0] - pivot[0], point[1] - pivot[1]];
            let size = a * d - b * c;
            MapResult::Point([moved[0] + (d * x - b * y) / size, moved[1] + (a * y - c * x) / size])
        }
        _ => MapResult::Unsupported,
    }
}

/// Where the shader above can show any of `input`. The result is slightly too
/// large, to allow for rounding in the shader.
fn transformed(input: Area, matrix: &[f32; 4], pivot: &[f32; 2], moved: &[f32; 2]) -> Area {
    if input.is_empty() {
        return Area::EMPTY;
    }
    let [a, b, c, d] = matrix.map(f64::from);
    let (pivot, moved) = (pivot.map(f64::from), moved.map(f64::from));
    let size = a * d - b * c;
    let inverse = [d / size, -b / size, -c / size, a / size];
    let mut area = Area::EMPTY;
    for [x, y] in [[input.min[0], input.min[1]], [input.max[0], input.min[1]], [input.min[0], input.max[1]], input.max] {
        let q = [f64::from(x) - pivot[0], f64::from(y) - pivot[1]];
        let row = |i: usize| inverse[2 * i] * q[0] + inverse[2 * i + 1] * q[1];
        let from = [row(0), row(1)];
        // How far off the shader's input position may be, then the same in the output.
        let off = |i: usize| {
            let products = f64::from(matrix[2 * i]).abs() * from[0].abs() + f64::from(matrix[2 * i + 1]).abs() * from[1].abs();
            1e-6 * (products + pivot[i].abs() + q[i].abs())
        };
        let slack = |i: usize| {
            inverse[2 * i].abs() * off(0) + inverse[2 * i + 1].abs() * off(1) + 1e-6 * (from[i].abs() + moved[i].abs())
        };
        let p = [0, 1].map(|i| from[i] + moved[i]);
        let corner = Area {
            min: [0, 1].map(|i| (p[i] - slack(i)) as f32),
            max: [0, 1].map(|i| (p[i] + slack(i)) as f32),
        };
        if corner.has_nan() {
            return Area::EVERYWHERE;
        }
        area = area.union(corner);
    }
    area
}
