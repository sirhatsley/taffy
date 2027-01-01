//! Flipping, cropping, pinning, repeating and shaking a picture.

use studio_api::warp::{AFFINE, P, WARP, Warp, X, Y, center, center_spot, middle, outline, page, with_page};
use studio_api::affine;
use studio_api::{Area, Eval, GpuType, GpuValue, Look, MapResult, NodeType, Setting};
use std::f32::consts::TAU;

const EDGES: [Setting; 4] = [
    Setting::number("left", "Left", 480.0, 1.0),
    Setting::number("top", "Top", 270.0, 1.0),
    Setting::number("right", "Right", 1440.0, 1.0),
    Setting::number("bottom", "Bottom", 810.0, 1.0),
];

/// The frame between two corners, whichever way round they are.
fn frame(eval: &Eval) -> [f32; 4] {
    let [l, t, r, b] = [("left", 480.0), ("top", 270.0), ("right", 1440.0), ("bottom", 810.0)].map(|(n, d)| eval.number(n, d));
    [l.min(r), t.min(b), l.max(r), t.max(b)]
}
fn corners([l, t, r, b]: [f32; 4]) -> [P; 4] {
    [[l, t], [r, t], [r, b], [l, b]]
}
/// Half of the page, in its middle.
fn inner(page: P) -> Vec<(&'static str, f32)> {
    vec![("left", page[0] / 4.0), ("top", page[1] / 4.0), ("right", page[0] * 0.75), ("bottom", page[1] * 0.75)]
}
const FRAMED: Warp = Warp {
    group: "Transform",
    starting: inner,
    look: Look::Resize,
    spots: |e| {
        let [l, t, r, b] = [("left", 480.0), ("top", 270.0), ("right", 1440.0), ("bottom", 810.0)].map(|(n, d)| e.number(n, d));
        vec![
            (["left", "top"], [l, t], "Move this corner"),
            (["right", "top"], [r, t], "Move this corner"),
            (["right", "bottom"], [r, b], "Move this corner"),
            (["left", "bottom"], [l, b], "Move this corner"),
        ]
    },
    lines: |e| vec![outline(corners(frame(e)))],
    ..WARP
};
fn within(v: &[f32], p: P) -> bool {
    p[0] >= v[0] && p[1] >= v[1] && p[0] < v[2] && p[1] < v[3]
}

/// The corners of the page in the order around it, and the settings for them.
const PINS: [[&str; 2]; 4] = [["x0", "y0"], ["x1", "y1"], ["x2", "y2"], ["x3", "y3"]];
fn pins(eval: &Eval) -> [P; 4] {
    let [w, h] = page(eval);
    let start = corners([0.0, 0.0, w, h]);
    std::array::from_fn(|i| [0, 1].map(|k| eval.number(PINS[i][k], start[i][k])))
}

/// Goes from the picture back to the page: `[a, b, c, d, e, f, g, h, i]`, where a
/// point is `(ax + by + c, dx + ey + f) / (gx + hy + i)`. The divisor is positive
/// on the side that shows. `None` if the corners don't span anything.
fn pinned(at: [P; 4], [w, h]: P) -> Option<[f32; 9]> {
    let q = at.map(|p| p.map(f64::from));
    // From the unit square to the corners, after Heckbert.
    let sum = [0, 1].map(|k| q[0][k] - q[1][k] + q[2][k] - q[3][k]);
    let (a, b) = ([0, 1].map(|k| q[1][k] - q[2][k]), [0, 1].map(|k| q[3][k] - q[2][k]));
    let cross = a[0] * b[1] - b[0] * a[1];
    let g = (sum[0] * b[1] - b[0] * sum[1]) / cross;
    let i = (a[0] * sum[1] - sum[0] * a[1]) / cross;
    let row = |k: usize| [q[1][k] - q[0][k] + g * q[1][k], q[3][k] - q[0][k] + i * q[3][k], q[0][k]];
    let m = [row(0), row(1), [g, i, 1.0]];
    let minor = |r: [usize; 2], c: [usize; 2]| m[r[0]][c[0]] * m[r[1]][c[1]] - m[r[0]][c[1]] * m[r[1]][c[0]];
    let mut back = [
        [minor([1, 2], [1, 2]), -minor([0, 2], [1, 2]), minor([0, 1], [1, 2])],
        [-minor([1, 2], [0, 2]), minor([0, 2], [0, 2]), -minor([0, 1], [0, 2])],
        [minor([1, 2], [0, 1]), -minor([0, 2], [0, 1]), minor([0, 1], [0, 1])],
    ];
    for k in 0..3 {
        back[0][k] *= f64::from(w);
        back[1][k] *= f64::from(h);
    }
    // One where the middle of the page went.
    let half = [0.5, 0.5, 1.0];
    let to = m.map(|r| r[0] * half[0] + r[1] * half[1] + r[2] * half[2]);
    let middle = [to[0] / to[2], to[1] / to[2]];
    let scale = back[2][0] * middle[0] + back[2][1] * middle[1] + back[2][2];
    let out: [f32; 9] = std::array::from_fn(|n| (back[n / 3][n % 3] / scale) as f32);
    (out.iter().all(|n| n.is_finite()) && cross.abs() > 1e-6).then_some(out)
}
fn project(m: &[f32], p: P) -> Option<P> {
    let row = |i: usize| m[i] * p[0] + m[i + 1] * p[1] + m[i + 2];
    let w = row(6);
    (w > 1e-4).then(|| [row(0) / w, row(3) / w])
}
/// The other way: solves the two equations for the point.
fn unproject(m: &[f32], q: P) -> Option<P> {
    let m: Vec<f64> = m.iter().map(|n| f64::from(*n)).collect();
    let q = q.map(f64::from);
    let line = |r: usize, q: f64| [m[r] - q * m[6], m[r + 1] - q * m[7], q * m[8] - m[r + 2]];
    let (a, b) = (line(0, q[0]), line(3, q[1]));
    let size = a[0] * b[1] - a[1] * b[0];
    let p = [(a[2] * b[1] - a[1] * b[2]) / size, (a[0] * b[2] - a[2] * b[0]) / size];
    let front = m[6] * p[0] + m[7] * p[1] + m[8] > 1e-4;
    (front && p.iter().all(|n| n.is_finite())).then(|| p.map(|n| n as f32))
}

/// Where a point is in the first piece of a kaleidoscope. The numbers are the
/// middle, the angle, the size of a piece, and whether every other one is mirrored.
fn folded(v: &[f32], p: P) -> P {
    let d = [p[0] - v[0], p[1] - v[1]];
    let angle = d[1].atan2(d[0]) - v[2];
    let double = v[3] * (1.0 + v[4]);
    let mut a = angle - (angle / double).floor() * double;
    if a > v[3] {
        a = double - a;
    }
    let length = d[0].hypot(d[1]);
    [v[0] + length * (a + v[2]).cos(), v[1] + length * (a + v[2]).sin()]
}

/// A number from -1 to 1 that changes smoothly over time.
fn sway(time: f32, seed: f32, which: u32) -> f32 {
    let at = |n: f32| {
        let mut h = (n as i32 as u32).wrapping_mul(0x9E37_79B1) ^ (seed as u32).wrapping_mul(0x85EB_CA77) ^ which.wrapping_mul(0xC2B2_AE3D);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        (h ^ (h >> 15)) as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let (start, t) = (time.floor(), time - time.floor());
    at(start) + (at(start + 1.0) - at(start)) * t * t * (3.0 - 2.0 * t)
}

pub fn all() -> impl Iterator<Item = Box<dyn NodeType>> {
    [
        Warp {
            id: "core.flip",
            about: "Mirrors from left to right, or from top to bottom",
            label: "Flip",
            settings: const { &[Setting::switch("across", "Left and right", true), Setting::switch("down", "Up and down", false), X, Y] },
            starting: middle,
            spots: center_spot,
            evaluate: |e| {
                let sign = |on| if on { -1.0 } else { 1.0 };
                let at = center(e);
                affine::values([sign(e.switch("across", true)), 0.0, 0.0, sign(e.switch("down", false))], at, at)
            },
            ..AFFINE
        },
        Warp {
            id: "core.crop",
            about: "Cuts off what is outside a frame",
            label: "Crop",
            settings: const { &[EDGES[0], EDGES[1], EDGES[2], EDGES[3], Setting::switch("outside", "Keep outside", false).hint("Cuts a hole instead")] },
            params: &[("frame", GpuType::Vec4), ("outside", GpuType::Float)],
            evaluate: |e| vec![GpuValue::Vec4(frame(e)), GpuValue::Float(f32::from(u8::from(e.switch("outside", false))))],
            area: |v, input| {
                let cut = Area { min: [input.min[0].max(v[0]), input.min[1].max(v[1])], max: [input.max[0].min(v[2]), input.max[1].min(v[3])] };
                match () {
                    () if v[4] > 0.0 => input,
                    () if cut.is_empty() => Area::EMPTY,
                    () => cut,
                }
            },
            to_input: |v, p| if within(v, p) == (v[4] > 0.0) { MapResult::Outside } else { MapResult::Point(p) },
            to_output: |v, p| if within(v, p) == (v[4] > 0.0) { MapResult::Outside } else { MapResult::Point(p) },
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let inside = all(p >= params.frame.xy) && all(p < params.frame.zw);
                if (inside == (params.outside > 0.0)) { return vec4f(0.0); }
                return input_image(p, ctx);
            }",
            ..FRAMED
        },
        Warp {
            id: "core.cornerPin",
            about: "Pulls the four corners to any place",
            label: "Corner Pin",
            group: "Transform",
            points: |e| pins(e).into_iter().zip(PINS).flat_map(|(p, names)| names.into_iter().zip(p)).collect(),
            starting: |page| with_page(page, vec![]),
            spots: |e| pins(e).into_iter().zip(PINS).map(|(p, names)| (names, p, "Drag this corner of the page")).collect(),
            look: Look::Point,
            lines: |e| vec![outline(pins(e))],
            params: &[("across", GpuType::Vec4), ("down", GpuType::Vec4), ("last", GpuType::Float)],
            evaluate: |e| {
                let m = pinned(pins(e), page(e)).unwrap_or([0.0; 9]);
                vec![GpuValue::Vec4([m[0], m[1], m[2], m[3]]), GpuValue::Vec4([m[4], m[5], m[6], m[7]]), GpuValue::Float(m[8])]
            },
            area: |v, input| {
                if input.is_empty() || v.iter().all(|n| *n == 0.0) {
                    return Area::EMPTY;
                }
                let at = |x: f32, y: f32| unproject(v, [x, y]);
                let all = [at(input.min[0], input.min[1]), at(input.max[0], input.min[1]), at(input.min[0], input.max[1]), at(input.max[0], input.max[1])];
                // Past the horizon there is no end.
                if all.iter().any(Option::is_none) {
                    return Area::EVERYWHERE;
                }
                let corner = |p: P| Area { min: p, max: p };
                all.into_iter().flatten().fold(Area::EMPTY, |a, p| a.union(corner(p))).grown(0.5)
            },
            to_input: |v, p| project(v, p).map_or(MapResult::Outside, MapResult::Point),
            to_output: |v, p| unproject(v, p).map_or(MapResult::Outside, MapResult::Point),
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let w = params.down.z * p.x + params.down.w * p.y + params.last;
                if (w <= 1e-4) { return vec4f(0.0); }
                let x = params.across.x * p.x + params.across.y * p.y + params.across.z;
                let y = params.across.w * p.x + params.down.x * p.y + params.down.y;
                return input_image(vec2f(x, y) / w, ctx);
            }",
            ..WARP
        },
        Warp {
            id: "core.tile",
            about: "Repeats the picture in rows and columns",
            label: "Tile",
            settings: const {
                &[EDGES[0], EDGES[1], EDGES[2], EDGES[3], Setting::switch("mirror", "Mirror every other", false).hint("The edges of the tiles always fit together then")]
            },
            params: &[("frame", GpuType::Vec4), ("mirror", GpuType::Float)],
            evaluate: |e| {
                let [l, t, r, b] = frame(e);
                // A tile without a size would be everywhere at once.
                vec![GpuValue::Vec4([l, t, r.max(l + 1.0), b.max(t + 1.0)]), GpuValue::Float(f32::from(u8::from(e.switch("mirror", false))))]
            },
            // The same part of the drawing shows in many places, and tools only
            // work in the first.
            to_input: |v, p| if within(v, p) { MapResult::Point(p) } else { MapResult::Ambiguous },
            to_output: |v, p| if within(v, p) { MapResult::Point(p) } else { MapResult::Outside },
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let size = params.frame.zw - params.frame.xy;
                let place = (p - params.frame.xy) / size;
                let cell = floor(place);
                var t = place - cell;
                let odd = abs(cell) % 2.0 == vec2f(1.0);
                if (params.mirror > 0.0) { t = select(t, 1.0 - t, odd); }
                return input_image(params.frame.xy + t * size, ctx);
            }",
            ..FRAMED
        },
        Warp {
            id: "core.kaleidoscope",
            about: "Mirrors one slice all around a point",
            label: "Kaleidoscope",
            group: "Transform",
            settings: const {
                &[
                    Setting::count("pieces", "Pieces", 6.0, 1.0, 64.0),
                    Setting::number("angle", "Angle", 0.0, 0.25).hint("Which piece of the picture is repeated"),
                    Setting::switch("mirror", "Mirror every other", true),
                    X,
                    Y,
                ]
            },
            starting: middle,
            spots: center_spot,
            lines: |e| {
                let (at, v) = (center(e), [e.number("angle", 0.0).to_radians(), TAU / pieces(e)]);
                let arm = |a: f32| [at[0] + 160.0 * e.unit * a.cos(), at[1] + 160.0 * e.unit * a.sin()];
                vec![studio_api::Line { points: vec![arm(v[0]), at, arm(v[0] + v[1])], style: studio_api::Style::Main }]
            },
            params: &[("middle", GpuType::Vec2), ("angle", GpuType::Float), ("piece", GpuType::Float), ("mirror", GpuType::Float)],
            evaluate: |e| {
                let count = pieces(e);
                // Mirrored pieces come in pairs.
                let mirror = f32::from(u8::from(e.switch("mirror", true) && count > 1.0));
                vec![GpuValue::Vec2(center(e)), GpuValue::Float(e.number("angle", 0.0).to_radians()), GpuValue::Float(TAU / count), GpuValue::Float(mirror)]
            },
            to_input: |v, p| {
                let q = folded(v, p);
                if (q[0] - p[0]).hypot(q[1] - p[1]) < 0.05 { MapResult::Point(p) } else { MapResult::Ambiguous }
            },
            to_output: |v, p| {
                let q = folded(v, p);
                if (q[0] - p[0]).hypot(q[1] - p[1]) < 0.05 { MapResult::Point(p) } else { MapResult::Outside }
            },
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let d = p - params.middle;
                let angle = atan2(d.y, d.x) - params.angle;
                let pair = params.piece * (1.0 + params.mirror);
                var a = angle - floor(angle / pair) * pair;
                if (a > params.piece) { a = pair - a; }
                a += params.angle;
                return input_image(params.middle + length(d) * vec2f(cos(a), sin(a)), ctx);
            }",
            ..WARP
        },
        Warp {
            id: "core.shake",
            about: "Shakes like a camera held by hand",
            label: "Camera Shake",
            settings: const {
                &[
                    Setting::slider("amount", "Amount", 100.0, 0.0, 200.0).hint("Animate this to let a shake start or fade out"),
                    Setting::slider("moveX", "Left and right", 20.0, 0.0, 300.0),
                    Setting::slider("moveY", "Up and down", 20.0, 0.0, 300.0),
                    Setting::slider("turn", "Turning", 1.0, 0.0, 45.0).hint("In degrees"),
                    Setting::slider("zoom", "Zooming", 0.0, 0.0, 50.0).hint("As a percentage"),
                    Setting::slider("hold", "Slowness", 2.0, 1.0, 48.0).hint("How many frames it takes to get from one place to the next"),
                    Setting::count("seed", "Seed", 0.0, 0.0, 1000.0).hint("Another number gives another shake"),
                    X.hidden(),
                    Y.hidden(),
                ]
            },
            starting: middle,
            spots: center_spot,
            evaluate: |e| {
                let amount = e.number("amount", 100.0) / 100.0;
                let (time, seed) = (e.time / e.number("hold", 2.0).max(1.0), e.number("seed", 0.0));
                let by = |name, default, which| e.number(name, default) * amount * sway(time, seed, which);
                let at = center(e);
                let to = [at[0] + by("moveX", 20.0, 0), at[1] + by("moveY", 20.0, 1)];
                affine::turned(by("turn", 1.0, 2), (1.0 + by("zoom", 0.0, 3) / 100.0).max(0.01), at, to)
            },
            ..AFFINE
        },
    ]
    .into_iter()
    .map(|w| Box::new(w) as Box<dyn NodeType>)
}

fn pieces(eval: &Eval) -> f32 {
    eval.number("pieces", 6.0).round().clamp(1.0, 64.0)
}
