//! Nodes that make a picture from nothing: patterns, shapes and light. Every
//! sample is at a place of its own in the pixel, so hard edges come out smooth.

use studio_api::simple::{COLOR, Simple};
use studio_api::{Area, NodeType, Role, Setting};

const WHITE: [f32; 4] = [1.0; 4];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

const SOURCE: Simple = Simple { group: "Generate", role: Role::Source, ..COLOR };
const X: Setting = Setting::number("x", "X", 960.0, 1.0);
const Y: Setting = Setting::number("y", "Y", 540.0, 1.0);
const ANGLE: Setting = Setting::slider("angle", "Angle", 0.0, -180.0, 180.0);
const SOFT: Setting = Setting::slider("softness", "Softness", 0.0, 0.0, 200.0);

/// Around a place that can be dragged, at first the middle of the page.
const PLACED: Simple = Simple { place: Some(["x", "y"]), starting: |page| vec![("x", page[0] / 2.0), ("y", page[1] / 2.0)], ..SOURCE };
const BOX: Simple = Simple {
    size: &["width", "height"],
    starting: |page| vec![("x", page[0] / 2.0), ("y", page[1] / 2.0), ("width", page[0] / 3.0), ("height", page[1] / 3.0)],
    // However it is turned.
    bounds: Some(|v| square(v[0], v[1], v[2].hypot(v[3]) / 2.0 + v[7])),
    ..PLACED
};

fn square(x: f32, y: f32, half: f32) -> Area {
    Area { min: [x - half, y - half], max: [x + half, y + half] }
}

/// Shader code with what several of these use: `mixed`, which goes from one color
/// to another evenly to the eye, and `turned`.
macro_rules! with_helpers {
    ($code:literal) => {
        concat!(
            "fn mixed(a: vec4f, b: vec4f, t: f32) -> vec4f {
                let opacity = mix(a.a, b.a, t);
                let color = mix(to_display(a.rgb) * a.a, to_display(b.rgb) * b.a, t) / max(opacity, 1e-5);
                return vec4f(from_display(color) * opacity, opacity);
            }
            fn turned(p: vec2f, angle: f32) -> vec2f {
                let a = radians(angle);
                return vec2f(p.x * cos(a) + p.y * sin(a), p.y * cos(a) - p.x * sin(a));
            }
            ",
            $code
        )
    };
}

/// The settings of a rectangle and an ellipse, with their corners or without.
macro_rules! shape {
    ($($more:expr),*) => {
        const {
            &[
                X, Y,
                Setting::slider("width", "Width", 640.0, 0.0, 4000.0),
                Setting::slider("height", "Height", 360.0, 0.0, 4000.0),
                ANGLE,
                Setting::color("color", "Color", WHITE),
                Setting::slider("border", "Border", 0.0, 0.0, 200.0).hint("Draws only the edge, this wide. At 0 the shape is filled"),
                SOFT,
                $($more),*
            ]
        }
    };
}

pub fn all() -> impl Iterator<Item = Box<dyn NodeType>> {
    [
        Simple {
            id: "core.gradient",
            about: "Goes from one color to another",
            label: "Gradient",
            settings: const {
                &[
                    Setting::choice("shape", "Shape", &["Straight", "Round", "Around", "Diamond"]),
                    Setting::choice("beyond", "Past the end", &["Stays", "Repeats", "Goes back and forth"]),
                    Setting::color("start", "Start", BLACK),
                    Setting::color("finish", "End", WHITE),
                    X,
                    Y,
                    Setting::number("endX", "End X", 960.0, 1.0),
                    Setting::number("endY", "End Y", 1080.0, 1.0),
                ]
            },
            end: Some(["endX", "endY"]),
            starting: |page| vec![("x", page[0] / 2.0), ("y", 0.0), ("endX", page[0] / 2.0), ("endY", page[1])],
            kernel: with_helpers!(
                "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                    let way = vec2f(params.endX, params.endY) - vec2f(params.x, params.y);
                    let size = max(length(way), 1e-3);
                    let along = way / size;
                    let away = p - vec2f(params.x, params.y);
                    let q = vec2f(dot(away, along), dot(away, vec2f(-along.y, along.x))) / size;
                    var t = q.x;
                    if (params.shape == 1.0) { t = length(q); }
                    if (params.shape == 2.0) { t = fract(atan2(q.y, q.x) / 6.2831853); }
                    if (params.shape == 3.0) { t = abs(q.x) + abs(q.y); }
                    if (params.beyond == 1.0) { t = fract(t); }
                    if (params.beyond == 2.0) { t = 1.0 - abs(1.0 - 2.0 * fract(t / 2.0)); }
                    return mixed(params.start, params.finish, clamp(t, 0.0, 1.0));
                }"
            ),
            ..PLACED
        },
        Simple {
            id: "core.noise",
            about: "A soft random pattern",
            label: "Noise",
            settings: const {
                &[
                    Setting::size("size", "Size", 4.0, 1.0, 200.0),
                    Setting::slider("density", "Density", 50.0, 0.0, 100.0).hint("How much of it is light"),
                    Setting::switch("shades", "Shades", true).hint("Off gives only the two colors, without anything in between"),
                    Setting::switch("moves", "Changes each frame", true),
                    Setting::color("dark", "Dark", BLACK),
                    Setting::color("light", "Light", WHITE),
                ]
            },
            kernel: with_helpers!(
                "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                    let seed = 31u + u32(max(ctx.time, 0.0) * params.moves);
                    let n = random_at(p / params.size, seed).x;
                    let density = clamp(params.density / 100.0, 0.001, 0.999);
                    // Half of the shades are lighter than the density.
                    let shade = pow(n, log(density) / log(0.5));
                    return mixed(params.dark, params.light, select(step(1.0 - density, n), shade, params.shades > 0.0));
                }"
            ),
            ..SOURCE
        },
        Simple {
            id: "core.clouds",
            about: "Clouds or smoke, which can drift",
            label: "Clouds",
            settings: const {
                &[
                    Setting::size("size", "Size", 300.0, 5.0, 3000.0),
                    Setting::count("detail", "Detail", 5.0, 1.0, 8.0),
                    Setting::slider("roughness", "Roughness", 50.0, 0.0, 100.0).hint("How strong the small details are"),
                    Setting::slider("contrast", "Contrast", 50.0, 0.0, 100.0),
                    Setting::slider("cover", "Cover", 50.0, 0.0, 100.0).hint("More gives more of the light color"),
                    Setting::slider("speed", "Speed", 1.0, 0.0, 10.0).hint("How fast they change"),
                    Setting::number("driftX", "Drift X", 0.0, 0.1).hint("How far they move each frame"),
                    Setting::number("driftY", "Drift Y", 0.0, 0.1),
                    Setting::color("dark", "Dark", [0.05, 0.2, 0.55, 1.0]),
                    Setting::color("light", "Light", WHITE),
                    Setting::count("seed", "Seed", 1.0, 1.0, 999.0).hint("Another number gives other clouds"),
                ]
            },
            // It fades from one set of clouds to the next, where both are as
            // strong as one.
            kernel: with_helpers!(
                "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                    let now = max(ctx.time, 0.0) * params.speed / 24.0;
                    let part = fract(now);
                    let seed = u32(params.seed) * 1009u + u32(now);
                    let q = (p - ctx.time * vec2f(params.driftX, params.driftY)) / params.size;
                    let weights = vec2f(cos(part * 1.5707963), sin(part * 1.5707963));
                    var sum = 0.0;
                    var all = 0.0;
                    var strength = 1.0;
                    var scale = 1.0;
                    for (var i = 0u; i < u32(params.detail); i++) {
                        let at = q * scale + f32(i) * vec2f(17.3, 9.1);
                        sum += strength * dot(vec2f(noise_at(at, seed + i * 131u), noise_at(at, seed + 1u + i * 131u)) - 0.5, weights);
                        all += strength * strength;
                        strength *= mix(0.2, 0.8, params.roughness / 100.0);
                        scale *= 2.03;
                    }
                    let sharp = exp2(params.contrast / 25.0 - 1.0);
                    let t = 0.5 + sum / sqrt(all) * sharp + (params.cover - 50.0) / 50.0 * (0.5 + 0.25 * sharp);
                    return mixed(params.dark, params.light, smoothstep(0.0, 1.0, t));
                }"
            ),
            ..SOURCE
        },
        Simple {
            id: "core.voronoi",
            about: "A pattern of cells, like scales or cracked earth",
            label: "Voronoi",
            settings: const {
                &[
                    Setting::choice("shows", "Shows", &["Cells", "Distance", "Borders"]),
                    Setting::size("size", "Size", 120.0, 4.0, 2000.0),
                    Setting::slider("randomness", "Randomness", 100.0, 0.0, 100.0),
                    Setting::slider("speed", "Speed", 0.0, 0.0, 10.0).hint("How fast the cells move around"),
                    Setting::slider("border", "Border", 8.0, 0.0, 100.0).hint("How wide the borders are"),
                    Setting::color("dark", "Dark", [0.02, 0.03, 0.1, 1.0]).hint("Also the color of the borders"),
                    Setting::color("light", "Light", [0.3, 0.7, 0.9, 1.0]),
                    Setting::count("seed", "Seed", 1.0, 1.0, 999.0),
                ]
            },
            kernel: with_helpers!(
                "fn middle_of(cell: vec2f, seed: f32, moved_by: f32, loose: f32) -> vec2f {
                    let r = random_at(cell, u32(seed) * 1009u);
                    let turn = moved_by * (0.5 + r.y) + r.x * 6.2831853;
                    let moved = mix(r, 0.5 + 0.4 * vec2f(cos(turn), sin(turn * 1.3)), step(0.0, moved_by));
                    return cell + mix(vec2f(0.5), moved, loose);
                }
                fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                    let q = p / params.size;
                    let loose = params.randomness / 100.0;
                    // Below 0, they stay where they are.
                    let moved_by = select(-1.0, max(ctx.time, 0.0) * params.speed * 0.1, params.speed > 0.0);
                    var nearest = 9.0;
                    var middle = vec2f(0.0);
                    var cell = vec2f(0.0);
                    for (var i = 0; i < 25; i++) {
                        let at = floor(q) + vec2f(f32(i % 5) - 2.0, f32(i / 5) - 2.0);
                        let m = middle_of(at, params.seed, moved_by, loose);
                        let d = distance(q, m);
                        if (d < nearest) { nearest = d; middle = m; cell = at; }
                    }
                    if (params.shows == 1.0) { return mixed(params.dark, params.light, clamp(nearest, 0.0, 1.0)); }
                    // The distance to the line halfway to each other middle.
                    var border = 9.0;
                    for (var i = 0; i < 25; i++) {
                        let m = middle_of(cell + vec2f(f32(i % 5) - 2.0, f32(i / 5) - 2.0), params.seed, moved_by, loose);
                        let way = m - middle;
                        if (dot(way, way) > 1e-6) { border = min(border, dot(0.5 * (m + middle) - q, normalize(way))); }
                    }
                    let on_border = border * params.size < params.border / 2.0;
                    if (params.shows == 2.0) { return mixed(params.light, params.dark, f32(on_border)); }
                    return mixed(params.dark, params.light, select(0.15 + 0.85 * random_at(cell, 77u + u32(params.seed)).x, 0.0, on_border));
                }"
            ),
            ..SOURCE
        },
        Simple {
            id: "core.checker",
            about: "A checkerboard",
            label: "Checker",
            settings: const {
                &[
                    X,
                    Y,
                    Setting::size("size", "Size", 80.0, 1.0, 2000.0),
                    ANGLE,
                    Setting::color("first", "Color 1", [0.8, 0.8, 0.8, 1.0]),
                    Setting::color("second", "Color 2", [0.35, 0.35, 0.35, 1.0]),
                ]
            },
            kernel: with_helpers!(
                "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                    let cell = floor(turned(p - vec2f(params.x, params.y), params.angle) / params.size);
                    let odd = fract((cell.x + cell.y) / 2.0) > 0.25;
                    return mixed(params.first, params.second, f32(odd));
                }"
            ),
            ..PLACED
        },
        Simple {
            id: "core.brick",
            about: "A wall of bricks",
            label: "Brick",
            settings: const {
                &[
                    X,
                    Y,
                    Setting::size("width", "Width", 160.0, 2.0, 2000.0),
                    Setting::size("height", "Height", 60.0, 2.0, 2000.0),
                    Setting::slider("mortar", "Gap", 8.0, 0.0, 100.0),
                    Setting::slider("offset", "Offset", 50.0, 0.0, 100.0).hint("How far every other row is shifted"),
                    Setting::slider("variation", "Variation", 60.0, 0.0, 100.0).hint("How much the bricks differ in color"),
                    Setting::color("first", "Brick 1", [0.45, 0.09, 0.05, 1.0]),
                    Setting::color("second", "Brick 2", [0.2, 0.03, 0.02, 1.0]),
                    Setting::color("between", "Gap color", [0.5, 0.45, 0.4, 1.0]),
                ]
            },
            kernel: with_helpers!(
                "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                    let size = vec2f(params.width, params.height);
                    var q = (p - vec2f(params.x, params.y)) / size;
                    let row = floor(q.y);
                    q.x += select(0.0, params.offset / 100.0, fract(row / 2.0) > 0.25);
                    let edge = (0.5 - abs(fract(q) - 0.5)) * size;
                    if (min(edge.x, edge.y) < params.mortar / 2.0) { return vec4f(params.between.rgb, 1.0) * params.between.a; }
                    return mixed(params.first, params.second, random_at(vec2f(floor(q.x), row), 41u).x * params.variation / 100.0);
                }"
            ),
            ..PLACED
        },
        Simple {
            id: "core.stripes",
            about: "Stripes at any angle",
            label: "Stripes",
            settings: const {
                &[
                    Setting::size("size", "Size", 60.0, 1.0, 2000.0).hint("From one stripe to the next"),
                    Setting::slider("part", "Width", 50.0, 0.0, 100.0).hint("How much of that the second color gets"),
                    Setting::slider("angle", "Angle", 45.0, -180.0, 180.0),
                    Setting::slider("softness", "Softness", 0.0, 0.0, 100.0),
                    Setting::number("shift", "Shift", 0.0, 1.0).hint("Animate it to make them move"),
                    Setting::color("first", "Color 1", WHITE),
                    Setting::color("second", "Color 2", [0.6, 0.03, 0.05, 1.0]),
                ]
            },
            kernel: with_helpers!(
                "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                    let along = fract((turned(p, params.angle).x - params.shift) / params.size);
                    let half = params.part / 200.0;
                    // How far from the middle of the second color.
                    let away = abs(along - 0.5);
                    let soft = max(params.softness / 400.0, 1e-5);
                    let t = select(1.0 - smoothstep(half - soft, half + soft, away), step(0.0001, half), half <= 0.0 || half >= 0.5);
                    return mixed(params.first, params.second, t);
                }"
            ),
            ..SOURCE
        },
        Simple {
            id: "core.rectangle",
            about: "A box, with round corners if you like",
            label: "Rectangle",
            settings: shape!(Setting::slider("round", "Round corners", 0.0, 0.0, 500.0)),
            kernel: with_helpers!(
                "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                    let half = max(vec2f(params.width, params.height) / 2.0, vec2f(0.0));
                    let corner = min(params.round, min(half.x, half.y));
                    let q = abs(turned(p - vec2f(params.x, params.y), params.angle)) - half + corner;
                    var away = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - corner;
                    if (params.border > 0.0) { away = abs(away + params.border / 2.0) - params.border / 2.0; }
                    let shown = select(step(away, 0.0), 1.0 - smoothstep(-params.softness, params.softness, away), params.softness > 0.0);
                    return vec4f(params.color.rgb, 1.0) * params.color.a * shown;
                }"
            ),
            ..BOX
        },
        Simple {
            id: "core.ellipse",
            about: "A circle or an oval",
            label: "Ellipse",
            settings: shape!(),
            kernel: with_helpers!(
                "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                    let half = max(vec2f(params.width, params.height) / 2.0, vec2f(1e-3));
                    let q = turned(p - vec2f(params.x, params.y), params.angle);
                    // About how far the edge is, and exactly 0 on it.
                    let rim = length(q / half);
                    var away = select(rim * (rim - 1.0) / max(length(q / (half * half)), 1e-9), -min(half.x, half.y), rim < 1e-4);
                    if (params.border > 0.0) { away = abs(away + params.border / 2.0) - params.border / 2.0; }
                    let shown = select(step(away, 0.0), 1.0 - smoothstep(-params.softness, params.softness, away), params.softness > 0.0);
                    return vec4f(params.color.rgb, 1.0) * params.color.a * shown;
                }"
            ),
            ..BOX
        },
        Simple {
            id: "core.starburst",
            about: "Rays or a star",
            label: "Starburst",
            settings: const {
                &[
                    X,
                    Y,
                    Setting::count("rays", "Rays", 16.0, 1.0, 200.0),
                    Setting::slider("part", "Width", 50.0, 0.0, 100.0).hint("How much of the circle the rays get"),
                    ANGLE.hint("Animate it to make the rays turn"),
                    Setting::slider("inner", "Inside", 0.0, 0.0, 2000.0).hint("Leaves the middle empty"),
                    Setting::slider("fade", "Fades after", 0.0, 0.0, 4000.0).hint("How far the rays reach. At 0 they never end"),
                    Setting::slider("softness", "Softness", 0.0, 0.0, 100.0),
                    Setting::color("color", "Rays color", [1.0, 0.75, 0.1, 1.0]),
                    Setting::color("behind", "Behind", [0.0, 0.0, 0.0, 0.0]).hint("Between the rays"),
                ]
            },
            kernel: with_helpers!(
                "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                    let q = turned(p - vec2f(params.x, params.y), params.angle);
                    let away = length(q);
                    let place = fract(atan2(q.y, q.x) / 6.2831853 * round(params.rays));
                    let half = params.part / 200.0;
                    let soft = max(params.softness / 400.0, 1e-5);
                    let side = min(place, 1.0 - place);
                    var ray = select(1.0 - smoothstep(half - soft, half + soft, side), step(0.0001, half), half <= 0.0 || half >= 0.5);
                    ray *= step(params.inner, away);
                    if (params.fade > 0.0) { ray *= 1.0 - smoothstep(0.0, 1.0, away / params.fade); }
                    let behind = vec4f(params.behind.rgb, 1.0) * params.behind.a;
                    let color = vec4f(params.color.rgb, 1.0) * params.color.a * ray;
                    return color + behind * (1.0 - color.a);
                }"
            ),
            ..PLACED
        },
        Simple {
            id: "core.lensFlare",
            about: "The spots of a bright light in a lens",
            label: "Lens Flare",
            settings: const {
                &[
                    Setting::number("x", "Light X", 480.0, 1.0),
                    Setting::number("y", "Light Y", 270.0, 1.0),
                    Setting::number("endX", "Middle X", 960.0, 1.0).hint("The spots line up through here, which is normally the middle of the page"),
                    Setting::number("endY", "Middle Y", 540.0, 1.0),
                    Setting::size("size", "Size", 200.0, 5.0, 2000.0),
                    Setting::slider("brightness", "Brightness", 100.0, 0.0, 400.0),
                    Setting::slider("streaks", "Streaks", 40.0, 0.0, 100.0),
                    Setting::slider("spots", "Spots", 50.0, 0.0, 100.0),
                    Setting::color("color", "Color", [1.0, 0.8, 0.55, 1.0]),
                ]
            },
            end: Some(["endX", "endY"]),
            starting: |page| vec![("x", page[0] / 4.0), ("y", page[1] / 4.0), ("endX", page[0] / 2.0), ("endY", page[1] / 2.0)],
            // It adds light to what is behind it.
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let light = vec2f(params.x, params.y);
                let way = vec2f(params.endX, params.endY) - light;
                let q = (p - light) / params.size;
                let away = length(q);
                let color = params.color.rgb;
                let angle = atan2(q.y, q.x);
                // The light itself, a ring around it, and streaks.
                var sum = color * exp(-away * away * 6.0) * 1.2 + color * 0.12 / (1.0 + 12.0 * away * away);
                let ring = exp(-pow((away - 1.3) * 9.0, 2.0));
                sum += ring * 0.15 * vec3f(1.0, 0.5, 0.3) * color;
                let star = pow(abs(cos(angle * 3.0)), 60.0) + 0.5 * pow(abs(cos(angle * 3.0 + 1.2)), 90.0);
                sum += color * star * params.streaks / 100.0 * 0.8 / (1.0 + 5.0 * away) * (1.0 - smoothstep(1.0, 4.0, away));
                // Reflections on the line through the middle.
                let places = array<vec4f, 6>(vec4f(0.45, 0.16, 0.5, 0.0), vec4f(0.75, 0.3, 0.25, 1.0), vec4f(1.25, 0.1, 0.8, 2.0),
                    vec4f(1.5, 0.45, 0.2, 0.0), vec4f(1.85, 0.22, 0.5, 1.0), vec4f(2.3, 0.7, 0.18, 2.0));
                let tints = array<vec3f, 3>(vec3f(0.4, 1.0, 0.6), vec3f(1.0, 0.55, 0.3), vec3f(0.4, 0.6, 1.0));
                for (var i = 0; i < 6; i++) {
                    let spot = places[i];
                    let d = length(p - light - way * spot.x) / (params.size * spot.y);
                    let disc = (1.0 - smoothstep(0.92, 1.0, d)) * (0.35 + 0.65 * d * d);
                    sum += disc * spot.z * tints[i32(spot.w)] * color * params.spots / 100.0 * 0.8;
                }
                sum *= params.brightness / 100.0 * params.color.a;
                return vec4f(sum, min(max(sum.r, max(sum.g, sum.b)), 1.0) * 0.5);
            }",
            ..PLACED
        },
    ]
    .into_iter()
    .map(Simple::ready)
}
