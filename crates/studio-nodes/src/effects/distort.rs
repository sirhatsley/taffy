//! Bending the space that a picture is in.

use studio_api::warp::{P, WARP, Warp, X, Y, center, center_spot, circle, matte, middle, page, search, with_page};
use studio_api::{Area, Eval, GpuType, GpuValue, MapResult, NodeType, Setting};
use std::f32::consts::TAU;

const LENGTH: Setting = Setting::slider("length", "Wavelength", 200.0, 5.0, 2000.0);
const SPEED: Setting = Setting::number("speed", "Speed", 0.0, 0.01).hint("How many waves pass in 24 frames. 0 keeps them still");
const PHASE: Setting = Setting::number("phase", "Phase", 0.0, 1.0).hint("Shifts the waves. 360 is a whole one");

/// How far the waves have come on this frame, as an angle.
fn phase(eval: &Eval) -> f32 {
    ((eval.number("phase", 0.0) / 360.0 + eval.number("speed", 0.0) * eval.time / 24.0).rem_euclid(1.0)) * TAU
}

fn twirled(v: &[f32], p: P, back: f32) -> P {
    let d = [p[0] - v[0], p[1] - v[1]];
    let t = 1.0 - d[0].hypot(d[1]) / v[3];
    if t <= 0.0 {
        return p;
    }
    let (sin, cos) = (-v[2] * back * t * t * (3.0 - 2.0 * t)).sin_cos();
    [v[0] + d[0] * cos - d[1] * sin, v[1] + d[0] * sin + d[1] * cos]
}

fn waved(v: &[f32], p: P, back: f32) -> P {
    let by = back * v[2] * (TAU * (p[0] * v[0] + p[1] * v[1]) / v[3] - v[4]).sin();
    [p[0] - v[1] * by, p[1] + v[0] * by]
}

fn rippled(v: &[f32], p: P) -> P {
    let d = [p[0] - v[0], p[1] - v[1]];
    let length = d[0].hypot(d[1]);
    // It starts gently, since the middle can't go two ways.
    let by = v[2] * (length / (0.5 * v[3])).min(1.0) * (TAU * length / v[3] - v[4]).sin() / length.max(1e-3);
    [p[0] + d[0] * by, p[1] + d[1] * by]
}

/// Two numbers from -1 to 1 for a corner of a grid. The shader has the same.
fn corner(x: i32, y: i32, step: i32) -> P {
    let s = step as u32;
    let mut h = [
        (x as u32).wrapping_mul(1_597_334_677) ^ s.wrapping_mul(2_798_796_415),
        (y as u32).wrapping_mul(3_812_015_801) ^ s.wrapping_mul(1_979_697_957),
    ];
    for _ in 0..2 {
        h[0] = h[0].wrapping_add(h[1].wrapping_mul(1_664_525));
        h[1] = h[1].wrapping_add(h[0].wrapping_mul(1_664_525));
        h = h.map(|n| n ^ (n >> 16));
    }
    h.map(|n| (n >> 8) as f32 / 8_388_608.0 - 1.0)
}
fn mix(a: P, b: P, t: f32) -> P {
    [0, 1].map(|k| a[k] + (b[k] - a[k]) * t)
}
fn stirred(v: &[f32], p: P) -> P {
    let mut out = p;
    let (mut size, mut share) = (v[1], 1.0);
    let step = v[3].floor();
    let time = v[3] - step;
    let time = time * time * (3.0 - 2.0 * time);
    for layer in 0..v[2] as i32 {
        let q = p.map(|n| n / size);
        let cell = q.map(f32::floor);
        let t = [0, 1].map(|k| {
            let f = q[k] - cell[k];
            f * f * f * (f * (f * 6.0 - 15.0) + 10.0)
        });
        let (x, y) = (cell[0] as i32, cell[1] as i32);
        let at = |s: i32| {
            let top = mix(corner(x, y, s), corner(x + 1, y, s), t[0]);
            mix(top, mix(corner(x, y + 1, s), corner(x + 1, y + 1, s), t[0]), t[1])
        };
        let s = step as i32 + 7919 * layer + 104_729 * v[4] as i32;
        let by = mix(at(s), at(s + 1), time);
        (0..2).for_each(|k| out[k] += v[0] * share * by[k]);
        size *= 0.5;
        share *= 0.5;
    }
    out
}

/// The numbers are the middle, how far the corners of the page are from it, the
/// strength, and the zoom.
fn bulged(v: &[f32], p: P) -> Option<P> {
    let d = [(p[0] - v[0]) / v[4], (p[1] - v[1]) / v[4]];
    let r = (d[0] * d[0] + d[1] * d[1]) / (v[2] * v[2]);
    // Past this, it would come back.
    (1.0 + 3.0 * v[3] * r > 0.0).then(|| [0, 1].map(|k| v[k] + d[k] * (1.0 + v[3] * r)))
}

const POLAR: [&str; 2] = ["Roll up", "Unroll"];

pub fn all() -> impl Iterator<Item = Box<dyn NodeType>> {
    [
        Warp {
            id: "core.twirl",
            about: "Twists around a point",
            label: "Twirl",
            settings: const { &[Setting::number("angle", "Angle", 90.0, 0.5).hint("How far the middle turns, in degrees"), Setting::size("radius", "Radius", 300.0, 1.0, 5000.0), X, Y] },
            starting: middle,
            spots: center_spot,
            lines: |e| vec![circle(center(e), e.number("radius", 300.0))],
            params: &[("middle", GpuType::Vec2), ("angle", GpuType::Float), ("radius", GpuType::Float)],
            evaluate: |e| vec![GpuValue::Vec2(center(e)), GpuValue::Float(e.number("angle", 90.0).to_radians()), GpuValue::Float(e.number("radius", 300.0).max(0.01))],
            // Something small can end up anywhere in the circle.
            area: |v, input| {
                let circle = Area { min: [v[0] - v[3], v[1] - v[3]], max: [v[0] + v[3], v[1] + v[3]] };
                let apart = (0..2).any(|k| input.max[k] < circle.min[k] || input.min[k] > circle.max[k]);
                if input.is_empty() || apart { input } else { input.union(circle) }
            },
            // Everything stays as far from the middle, so the way back is exact.
            to_input: |v, p| MapResult::Point(twirled(v, p, 1.0)),
            to_output: |v, p| MapResult::Point(twirled(v, p, -1.0)),
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let d = p - params.middle;
                let t = 1.0 - length(d) / params.radius;
                if (t <= 0.0) { return input_image(p, ctx); }
                let a = -params.angle * t * t * (3.0 - 2.0 * t);
                return input_image(params.middle + vec2f(d.x * cos(a) - d.y * sin(a), d.x * sin(a) + d.y * cos(a)), ctx);
            }",
            ..WARP
        },
        Warp {
            id: "core.wave",
            about: "Bends in waves that can move by themselves",
            label: "Wave",
            settings: const { &[Setting::slider("amount", "Amount", 20.0, 0.0, 300.0), LENGTH, Setting::slider("angle", "Direction", 0.0, -180.0, 180.0).hint("Where the waves go. 0 is to the right, and 90 is down"), SPEED, PHASE] },
            params: &[("way", GpuType::Vec2), ("amount", GpuType::Float), ("size", GpuType::Float), ("phase", GpuType::Float)],
            evaluate: |e| {
                let (sin, cos) = e.number("angle", 0.0).to_radians().sin_cos();
                vec![GpuValue::Vec2([cos, sin]), GpuValue::Float(e.number("amount", 20.0)), GpuValue::Float(e.number("length", 200.0).max(1.0)), GpuValue::Float(phase(e))]
            },
            area: |v, input| input.grown(v[2].abs()),
            // It moves things sideways, which doesn't change where they are along
            // the wave.
            to_input: |v, p| MapResult::Point(waved(v, p, 1.0)),
            to_output: |v, p| MapResult::Point(waved(v, p, -1.0)),
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let by = params.amount * sin(6.2831853 * dot(p, params.way) / params.size - params.phase);
                return input_image(p + by * vec2f(-params.way.y, params.way.x), ctx);
            }",
            ..WARP
        },
        Warp {
            id: "core.ripple",
            about: "Makes rings, like a stone in water",
            label: "Ripple",
            settings: const { &[Setting::slider("amount", "Amount", 12.0, 0.0, 200.0), LENGTH, SPEED, PHASE, X, Y] },
            starting: middle,
            spots: center_spot,
            params: &[("middle", GpuType::Vec2), ("amount", GpuType::Float), ("size", GpuType::Float), ("phase", GpuType::Float)],
            evaluate: |e| {
                vec![GpuValue::Vec2(center(e)), GpuValue::Float(e.number("amount", 12.0)), GpuValue::Float(e.number("length", 200.0).max(1.0)), GpuValue::Float(phase(e))]
            },
            area: |v, input| input.grown(v[2].abs()),
            to_input: |v, p| MapResult::Point(rippled(v, p)),
            to_output: |v, p| search(p, |p| rippled(v, p)),
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let d = p - params.middle;
                let away = length(d);
                let by = params.amount * min(away / (0.5 * params.size), 1.0) * sin(6.2831853 * away / params.size - params.phase);
                return input_image(p + d * by / max(away, 1e-3), ctx);
            }",
            ..WARP
        },
        Warp {
            id: "core.turbulence",
            about: "Wobbles everywhere, like heat or water",
            label: "Turbulence",
            settings: const {
                &[
                    Setting::slider("amount", "Amount", 30.0, 0.0, 300.0),
                    Setting::size("size", "Size", 200.0, 5.0, 2000.0),
                    Setting::count("detail", "Detail", 2.0, 1.0, 6.0).hint("How many times it is repeated at half the size"),
                    Setting::number("speed", "Speed", 1.0, 0.01).hint("How often it changes completely in 24 frames. 0 keeps it still"),
                    Setting::number("evolution", "Evolution", 0.0, 0.01).hint("Animate this instead of using Speed to decide when it changes"),
                    Setting::count("seed", "Seed", 0.0, 0.0, 1000.0),
                ]
            },
            params: &[("amount", GpuType::Float), ("size", GpuType::Float), ("detail", GpuType::Float), ("time", GpuType::Float), ("seed", GpuType::Float)],
            evaluate: |e| {
                let time = e.number("evolution", 0.0) + e.number("speed", 1.0) * e.time / 24.0;
                let whole = |name, default: f32, most| GpuValue::Float(e.number(name, default).round().clamp(0.0, most));
                vec![
                    GpuValue::Float(e.number("amount", 30.0)),
                    GpuValue::Float(e.number("size", 200.0).max(1.0)),
                    whole("detail", 2.0, 6.0),
                    GpuValue::Float(time.clamp(-1e5, 1e5)),
                    whole("seed", 0.0, 1000.0),
                ]
            },
            // All the repeats together move at most twice as far, both ways.
            area: |v, input| input.grown(2.0 * v[0].abs()),
            to_input: |v, p| MapResult::Point(stirred(v, p)),
            to_output: |v, p| search(p, |p| stirred(v, p)),
            kernel: "
            fn corner(x: i32, y: i32, step: i32) -> vec2f {
                var h = vec2u(bitcast<u32>(x) * 1597334677u ^ bitcast<u32>(step) * 2798796415u, bitcast<u32>(y) * 3812015801u ^ bitcast<u32>(step) * 1979697957u);
                h.x += h.y * 1664525u;
                h.y += h.x * 1664525u;
                h ^= h >> vec2u(16u);
                h.x += h.y * 1664525u;
                h.y += h.x * 1664525u;
                h ^= h >> vec2u(16u);
                return vec2f(h >> vec2u(8u)) / 8388608.0 - 1.0;
            }
            fn field(cell: vec2i, t: vec2f, s: i32) -> vec2f {
                let top = mix(corner(cell.x, cell.y, s), corner(cell.x + 1, cell.y, s), t.x);
                let bottom = mix(corner(cell.x, cell.y + 1, s), corner(cell.x + 1, cell.y + 1, s), t.x);
                return mix(top, bottom, t.y);
            }
            fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                var moved = vec2f(0.0);
                var size = params.size;
                var share = 1.0;
                let step_now = floor(params.time);
                let f = params.time - step_now;
                let blend = f * f * (3.0 - 2.0 * f);
                for (var i = 0; i < i32(params.detail); i++) {
                    let q = p / size;
                    let cell = floor(q);
                    let u = q - cell;
                    let t = u * u * u * (u * (u * 6.0 - 15.0) + 10.0);
                    let s = i32(step_now) + 7919 * i + 104729 * i32(params.seed);
                    moved += share * mix(field(vec2i(cell), t, s), field(vec2i(cell), t, s + 1), blend);
                    size *= 0.5;
                    share *= 0.5;
                }
                return input_image(p + params.amount * moved, ctx);
            }",
            ..WARP
        },
        Warp {
            id: "core.lens",
            about: "Bulges or pinches like a camera lens",
            label: "Lens Distortion",
            settings: const {
                &[
                    Setting::slider("amount", "Amount", 30.0, -100.0, 100.0).hint("More than 0 bulges out like a wide lens, and less pinches in"),
                    Setting::slider("zoom", "Zoom", 100.0, 10.0, 400.0).hint("Hides the edges, or shows more of them"),
                    X,
                    Y,
                ]
            },
            starting: |page| with_page(page, middle(page)),
            spots: center_spot,
            params: &[("middle", GpuType::Vec2), ("reach", GpuType::Float), ("strength", GpuType::Float), ("zoom", GpuType::Float)],
            evaluate: |e| {
                let ([w, h], amount) = (page(e), e.number("amount", 30.0) / 100.0);
                // Pinching harder than this would fold the corners of the page.
                let strength = if amount < 0.0 { amount * 0.3 } else { amount };
                vec![GpuValue::Vec2(center(e)), GpuValue::Float(w.hypot(h) / 2.0), GpuValue::Float(strength), GpuValue::Float((e.number("zoom", 100.0) / 100.0).max(0.01))]
            },
            to_input: |v, p| bulged(v, p).map_or(MapResult::Outside, MapResult::Point),
            to_output: |v, q| {
                let d = [q[0] - v[0], q[1] - v[1]];
                let wanted = d[0].hypot(d[1]) / v[2];
                // The distance r where r + kr^3 is the one wanted.
                let most = if v[3] < 0.0 { (-1.0 / (3.0 * v[3])).sqrt() } else { f32::MAX };
                if wanted > most * (1.0 + v[3] * most * most) && v[3] < 0.0 {
                    return MapResult::Outside;
                }
                let mut r = wanted.min(most * 0.99);
                for _ in 0..40 {
                    r = (r - (r + v[3] * r * r * r - wanted) / (1.0 + 3.0 * v[3] * r * r)).clamp(0.0, most);
                }
                let by = if wanted > 0.0 { r / wanted } else { 1.0 } * v[4];
                MapResult::Point([v[0] + d[0] * by, v[1] + d[1] * by])
            },
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let d = (p - params.middle) / params.zoom;
                let r = dot(d, d) / (params.reach * params.reach);
                if (1.0 + 3.0 * params.strength * r <= 0.0) { return vec4f(0.0); }
                return input_image(params.middle + d * (1.0 + params.strength * r), ctx);
            }",
            ..WARP
        },
        Warp {
            id: "core.polar",
            about: "Wraps the picture around a point, or unwraps it",
            label: "Polar Coordinates",
            settings: const {
                &[
                    Setting::choice("does", "Does", &POLAR).hint("Rolls the page up into a disc, with its top in the middle, or unrolls a disc"),
                    Setting::size("radius", "Radius", 540.0, 1.0, 5000.0),
                    Setting::number("angle", "Angle", 0.0, 0.5).hint("Where the sides of the page meet. At 0, that is at the top"),
                    X,
                    Y,
                ]
            },
            starting: |page| with_page(page, [middle(page), vec![("radius", page[0].min(page[1]) / 2.0)]].concat()),
            spots: center_spot,
            lines: |e| vec![circle(center(e), e.number("radius", 540.0))],
            params: &[("middle", GpuType::Vec2), ("page", GpuType::Vec2), ("radius", GpuType::Float), ("angle", GpuType::Float), ("unroll", GpuType::Float)],
            evaluate: |e| {
                vec![
                    GpuValue::Vec2(center(e)),
                    GpuValue::Vec2(page(e)),
                    GpuValue::Float(e.number("radius", 540.0).max(0.01)),
                    GpuValue::Float(e.number("angle", 0.0).to_radians() - TAU / 4.0),
                    GpuValue::Float(e.choice("does", &POLAR) as f32),
                ]
            },
            area: |v, input| match () {
                () if input.is_empty() => input,
                () if v[6] > 0.0 => Area { min: [0.0; 2], max: [v[2], v[3]] },
                () => Area { min: [v[0] - v[4], v[1] - v[4]], max: [v[0] + v[4], v[1] + v[4]] },
            },
            // A line across the seam would go all the way round, so tools don't
            // work through this one.
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                if (params.unroll > 0.0) {
                    let t = p / params.page;
                    if (any(t < vec2f(0.0)) || any(t >= vec2f(1.0))) { return vec4f(0.0); }
                    let a = params.angle + t.x * 6.2831853;
                    return input_image(params.middle + t.y * params.radius * vec2f(cos(a), sin(a)), ctx);
                }
                let d = p - params.middle;
                let away = length(d) / params.radius;
                if (away >= 1.0) { return vec4f(0.0); }
                return input_image(vec2f(fract((atan2(d.y, d.x) - params.angle) / 6.2831853), away) * params.page, ctx);
            }",
            ..WARP
        },
        Warp {
            id: "core.displaceBy",
            about: "Moves parts of a picture by how bright another one is",
            label: "Displace by Picture",
            settings: const {
                &[
                    Setting::choice("by", "By", &BY).hint("Red moves things across and green moves them down, or brightness moves them in one direction. Half gray leaves them where they are"),
                    Setting::slider("amount", "Amount", 50.0, -500.0, 500.0),
                    Setting::slider("angle", "Direction", 0.0, -180.0, 180.0).hint("Only for brightness"),
                ]
            },
            matte: matte("Map"),
            params: &[("ways", GpuType::Vec4), ("light", GpuType::Float)],
            evaluate: |e| {
                let amount = if e.is_connected(studio_model::MATTE) { e.number("amount", 50.0) } else { 0.0 };
                let (sin, cos) = e.number("angle", 0.0).to_radians().sin_cos();
                // How far red or brightness, and then green, move things.
                let way = if e.choice("by", &BY) == 0 { [amount, 0.0, 0.0, amount] } else { [amount * cos, amount * sin, 0.0, 0.0] };
                let light = f32::from(u8::from(e.choice("by", &BY) == 1));
                vec![GpuValue::Vec4(way), GpuValue::Float(light)]
            },
            area: |v, input| input.grown(v[..4].iter().fold(0.0, |most: f32, n| most.max(n.abs()))),
            // Only the shader knows the map, so tools work on the drawing as it is.
            to_input: |_, p| MapResult::Point(p),
            to_output: |_, p| MapResult::Point(p),
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                if (all(params.ways == vec4f(0.0))) { return input_image(p, ctx); }
                let m = matte_image(p, ctx);
                if (m.a <= 0.0) { return input_image(p, ctx); }
                let c = to_display(m.rgb / m.a);
                var v = c.rg;
                if (params.light > 0.0) { v = vec2f(luminance(c), 0.5); }
                v = clamp(2.0 * v - 1.0, vec2f(-1.0), vec2f(1.0)) * min(m.a, 1.0);
                // Things go where the map says, so this looks the other way.
                return input_image(p - v.x * params.ways.xy - v.y * params.ways.zw, ctx);
            }",
            ..WARP
        },
    ]
    .into_iter()
    .map(|w| Box::new(w) as Box<dyn NodeType>)
}
const BY: [&str; 2] = ["Red and green", "Brightness"];
