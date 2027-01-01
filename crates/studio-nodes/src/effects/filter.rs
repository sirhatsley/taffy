//! Nodes that light, blur, cut and combine pictures.
//!
//! Like all the program draws, these work out one sample of a pixel at a time.
//! The ones that look around use a few places per sample, different each time,
//! so a still picture gets smoother as it gathers samples.

use studio_api::simple::{COLOR, FILTER, Simple, change_color};
use studio_api::{NodeType, Role, Setting};

const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const QUALITY: Setting = Setting::count("quality", "Quality", 12.0, 4.0, 64.0).hint("More is smoother, and slower");
const AMOUNT: Setting = Setting::slider("amount", "Amount", 100.0, 0.0, 100.0);
/// How far a blur reaches compared with its radius. See `blur.rs`.
const REACH: f32 = 1.75;

const X: Setting = Setting::number("x", "X", 960.0, 1.0).hidden();
const Y: Setting = Setting::number("y", "Y", 540.0, 1.0).hidden();
/// Around a place that can be dragged, at first the middle of the page.
const AROUND: Simple = Simple { place: Some(["x", "y"]), starting: |page| vec![("x", page[0] / 2.0), ("y", page[1] / 2.0)], ..FILTER };

pub const BLEND_MODES: &[&str] =
    &["Normal", "Multiply", "Screen", "Overlay", "Soft light", "Add", "Subtract", "Difference", "Darken", "Lighten", "Color dodge", "Color burn"];

pub fn all() -> impl Iterator<Item = Box<dyn NodeType>> {
    [
        Simple {
            id: "core.cutter",
            about: "Keeps only the part that is inside, or outside, a second picture",
            label: "Cutter",
            group: "Composite",
            matte: Some("Matte"),
            settings: const {
                &[
                    Setting::choice("keep", "Keep", &["Outside", "Inside"]).hint("Which side of the matte stays"),
                    Setting::slider("strength", "Strength", 100.0, 0.0, 100.0),
                ]
            },
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let source = input_image(p, ctx);
                if (params.connected == 0.0 || source.a <= 0.0) { return source; }
                let inside = clamp(matte_image(p, ctx).a, 0.0, 1.0);
                return source * mix(1.0, select(1.0 - inside, inside, params.keep == 1.0), params.strength / 100.0);
            }",
            ..COLOR
        },
        Simple {
            id: "core.blend",
            about: "Mixes two pictures, such as by multiplying or adding them",
            label: "Blend",
            group: "Composite",
            role: Role::Flatten,
            matte: Some("On top"),
            settings: const {
                &[Setting::choice("mode", "Mode", BLEND_MODES), Setting::slider("opacity", "Opacity", 100.0, 0.0, 100.0)]
            },
            kernel: "
            fn soft(b: vec3f, s: vec3f) -> vec3f {
                let d = select(sqrt(b), ((16.0 * b - 12.0) * b + 4.0) * b, b <= vec3f(0.25));
                return select(b + (2.0 * s - 1.0) * (d - b), b - (1.0 - 2.0 * s) * b * (1.0 - b), s <= vec3f(0.5));
            }
            fn mixed(mode: u32, b: vec3f, s: vec3f) -> vec3f {
                switch mode {
                    case 1u: { return b * s; }
                    case 2u: { return b + s - b * s; }
                    case 3u: { return select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, b <= vec3f(0.5)); }
                    case 4u: { return soft(b, s); }
                    case 5u: { return b + s; }
                    case 6u: { return max(b - s, vec3f(0.0)); }
                    case 7u: { return abs(b - s); }
                    case 8u: { return min(b, s); }
                    case 9u: { return max(b, s); }
                    case 10u: { return min(b / max(1.0 - s, vec3f(1e-4)), vec3f(1.0)); }
                    case 11u: { return 1.0 - min((1.0 - b) / max(s, vec3f(1e-4)), vec3f(1.0)); }
                    default: { return s; }
                }
            }
            fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let back = input_image(p, ctx);
                let top = matte_image(p, ctx) * (params.opacity / 100.0);
                if (top.a <= 0.0) { return back; }
                if (back.a <= 0.0) { return top; }
                let own = top.rgb / top.a;
                let both = from_display(mixed(u32(params.mode), to_display(back.rgb / back.a), to_display(own)));
                let color = mix(own, both, min(back.a, 1.0));
                return vec4f(color * top.a + back.rgb * (1.0 - top.a), top.a + back.a * (1.0 - top.a));
            }",
            ..FILTER
        },
        Simple {
            id: "core.tone",
            about: "Darkens the part inside a second picture, for shadows on a character",
            label: "Tone",
            matte: Some("Shade"),
            settings: const {
                &[
                    Setting::color("color", "Color", [0.12, 0.08, 0.3, 1.0]).hint("The color of the shade, which darkens what is below"),
                    Setting::slider("amount", "Amount", 60.0, 0.0, 100.0),
                    Setting::switch("invert", "Outside the shape", false),
                ]
            },
            // Without a shape, everything is in the shade.
            kernel: change_color!(
                "let inside = select(1.0, clamp(matte_image(p, ctx).a, 0.0, 1.0), params.connected > 0.0);
                c *= mix(vec3f(1.0), params.color.rgb, mix(inside, 1.0 - inside, params.invert) * params.amount / 100.0);"
            ),
            group: "Light",
            ..COLOR
        },
        Simple {
            id: "core.highlight",
            about: "Lightens the part inside a second picture",
            label: "Highlight",
            matte: Some("Light"),
            settings: const {
                &[
                    Setting::color("color", "Color", [1.0, 0.85, 0.6, 1.0]).hint("The color of the light"),
                    Setting::slider("amount", "Amount", 40.0, 0.0, 100.0),
                    Setting::switch("invert", "Outside the shape", false),
                ]
            },
            kernel: change_color!(
                "let inside = select(1.0, clamp(matte_image(p, ctx).a, 0.0, 1.0), params.connected > 0.0);
                let light = to_display(params.color.rgb) * mix(inside, 1.0 - inside, params.invert) * params.amount / 100.0;
                let d = to_display(c);
                c = from_display(d + light - d * light);"
            ),
            group: "Light",
            ..COLOR
        },
        Simple {
            id: "core.glow",
            about: "Lets bright parts shine",
            label: "Glow",
            group: "Light",
            settings: const {
                &[
                    Setting::slider("radius", "Radius", 40.0, 0.0, 300.0),
                    Setting::slider("strength", "Strength", 60.0, 0.0, 300.0),
                    Setting::slider("threshold", "From", 0.0, 0.0, 100.0).hint("Only what is at least this light glows"),
                    Setting::color("color", "Color", [1.0; 4]).hint("Colors the glow"),
                    QUALITY,
                ]
            },
            reach: |v| v[0] * REACH,
            // It adds light, so what is behind stays visible.
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let source = input_image(p, ctx);
                let shift = random(ctx, 11u);
                let count = round(params.quality);
                let start = params.threshold / 100.0;
                var sum = vec4f(0.0);
                for (var i = 0u; i < u32(count); i++) {
                    let inside = (f32(i) + shift.x) / count;
                    let away = min(sqrt(-0.5 * log(max(1.0 - inside, 1e-4))), 1.75) * params.radius;
                    let angle = f32(i) * 2.3999632 + shift.y * 6.2831853;
                    let c = input_image(p + away * vec2f(cos(angle), sin(angle)), ctx);
                    let light = luminance(to_display(c.rgb / max(c.a, 1e-4)));
                    sum += c * smoothstep(start - 0.05, start + 0.05, light + 0.001 + step(start, 0.0));
                }
                let glow = sum / count * params.strength / 100.0 * vec4f(params.color.rgb * params.color.a, params.color.a);
                return vec4f(source.rgb + glow.rgb, source.a + (1.0 - min(source.a, 1.0)) * min(glow.a, 1.0) * 0.5);
            }",
            ..FILTER
        },
        Simple {
            id: "core.shadow",
            about: "Drops a shadow behind",
            label: "Drop Shadow",
            group: "Light",
            settings: const {
                &[
                    Setting::slider("angle", "Angle", 45.0, -180.0, 180.0).hint("Where the shadow goes. 0 is to the right, and 90 is down"),
                    Setting::slider("distance", "Distance", 30.0, 0.0, 300.0),
                    Setting::slider("blur", "Blur", 15.0, 0.0, 200.0),
                    Setting::color("color", "Color", BLACK),
                    Setting::slider("opacity", "Opacity", 50.0, 0.0, 100.0),
                    Setting::switch("only", "Only the shadow", false),
                    QUALITY,
                ]
            },
            reach: |v| v[1] + v[2] * REACH,
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                var source = vec4f(0.0);
                if (params.only == 0.0) {
                    source = input_image(p, ctx);
                    if (source.a >= 0.9999) { return source; }
                }
                let turn = radians(params.angle);
                let origin = p - params.distance * vec2f(cos(turn), sin(turn));
                let shift = random(ctx, 12u);
                let count = select(1.0, round(params.quality), params.blur > 0.0);
                var shade = 0.0;
                for (var i = 0u; i < u32(count); i++) {
                    let inside = (f32(i) + shift.x) / count;
                    let away = min(sqrt(-0.5 * log(max(1.0 - inside, 1e-4))), 1.75) * params.blur;
                    let angle = f32(i) * 2.3999632 + shift.y * 6.2831853;
                    shade += min(input_image(origin + away * vec2f(cos(angle), sin(angle)), ctx).a, 1.0);
                }
                let alpha = shade / count * params.color.a * params.opacity / 100.0;
                return source + (1.0 - source.a) * vec4f(params.color.rgb * alpha, alpha);
            }",
            ..FILTER
        },
        Simple {
            id: "core.outline",
            about: "Draws a line around everything",
            label: "Outline",
            settings: const {
                &[
                    Setting::slider("width", "Width", 12.0, 0.0, 100.0),
                    Setting::color("color", "Color", [1.0; 4]),
                    Setting::switch("only", "Only the outline", false),
                    Setting::count("quality", "Quality", 24.0, 8.0, 64.0).hint("More is smoother around thin lines, and slower"),
                ]
            },
            reach: |v| v[0],
            // Half of the places are on the edge of the outline, and the others
            // look for thin parts inside.
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let source = input_image(p, ctx);
                if (source.a >= 0.9999 && params.only == 0.0) { return source; }
                let shift = random(ctx, 13u);
                let count = round(params.quality);
                var near = source.a;
                for (var i = 0u; i < u32(count) && near < 0.9999; i++) {
                    let part = f32(i) / count;
                    let away = params.width * select(sqrt(fract(part * 2.0 + shift.y)), 1.0, i % 2u == 0u);
                    let angle = f32(i) * 2.3999632 + shift.x * 6.2831853;
                    near = max(near, input_image(p + away * vec2f(cos(angle), sin(angle)), ctx).a);
                }
                let line = params.color.a * clamp(near, 0.0, 1.0);
                let back = (1.0 - min(source.a, 1.0)) * vec4f(params.color.rgb * line, line);
                return select(source + back, back, params.only > 0.0);
            }",
            ..FILTER
        },
        Simple {
            id: "core.directionalBlur",
            about: "Smears in one direction, as when something is fast",
            label: "Directional Blur",
            settings: const {
                &[
                    Setting::slider("length", "Length", 60.0, 0.0, 500.0),
                    Setting::slider("angle", "Angle", 0.0, -180.0, 180.0),
                    Setting::switch("trail", "Only behind", false).hint("Leaves a trail on one side instead of blurring both ways"),
                    QUALITY,
                ]
            },
            reach: |v| v[0],
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let turn = radians(params.angle);
                let way = params.length * vec2f(cos(turn), sin(turn));
                let shift = random(ctx, 14u).x;
                let count = select(1.0, round(params.quality), params.length > 0.0);
                var sum = vec4f(0.0);
                for (var i = 0u; i < u32(count); i++) {
                    sum += input_image(p + way * ((f32(i) + shift) / count - 0.5 * (1.0 - params.trail)), ctx);
                }
                return sum / count;
            }",
            ..FILTER
        },
        Simple {
            id: "core.zoomBlur",
            about: "Smears towards a point",
            label: "Zoom Blur",
            settings: const { &[Setting::slider("amount", "Amount", 20.0, 0.0, 100.0), QUALITY, X, Y] },
            // Something can reach the edge from anywhere, so this is a guess that
            // is always enough.
            reach: |v| if v[0] > 0.0 { 1e6 } else { 0.0 },
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let middle = vec2f(params.x, params.y);
                let shift = random(ctx, 15u).x;
                let count = select(1.0, round(params.quality), params.amount > 0.0);
                var sum = vec4f(0.0);
                for (var i = 0u; i < u32(count); i++) {
                    let part = (f32(i) + shift) / count - 0.5;
                    sum += input_image(middle + (p - middle) * (1.0 + part * params.amount / 100.0), ctx);
                }
                return sum / count;
            }",
            ..AROUND
        },
        Simple {
            id: "core.spinBlur",
            about: "Smears around a point",
            label: "Spin Blur",
            settings: const { &[Setting::slider("angle", "Angle", 20.0, 0.0, 360.0), QUALITY, X, Y] },
            reach: |v| if v[0] > 0.0 { 1e6 } else { 0.0 },
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let middle = vec2f(params.x, params.y);
                let away = p - middle;
                let shift = random(ctx, 16u).x;
                let count = select(1.0, round(params.quality), params.angle > 0.0);
                var sum = vec4f(0.0);
                for (var i = 0u; i < u32(count); i++) {
                    let turn = radians(params.angle) * ((f32(i) + shift) / count - 0.5);
                    sum += input_image(middle + vec2f(away.x * cos(turn) - away.y * sin(turn), away.x * sin(turn) + away.y * cos(turn)), ctx);
                }
                return sum / count;
            }",
            ..AROUND
        },
        Simple {
            id: "core.sharpen",
            about: "Makes edges clearer",
            label: "Sharpen",
            settings: const { &[Setting::slider("amount", "Amount", 100.0, 0.0, 400.0), Setting::size("radius", "Radius", 4.0, 0.5, 50.0), QUALITY] },
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let source = input_image(p, ctx);
                if (source.a <= 0.0) { return source; }
                let shift = random(ctx, 17u);
                let count = round(params.quality);
                var sum = vec4f(0.0);
                for (var i = 0u; i < u32(count); i++) {
                    let away = sqrt((f32(i) + shift.x) / count) * params.radius;
                    let angle = f32(i) * 2.3999632 + shift.y * 6.2831853;
                    sum += input_image(p + away * vec2f(cos(angle), sin(angle)), ctx);
                }
                // Only the color gets sharper, and what is empty around it doesn't count.
                let around = sum.rgb / max(sum.a, 1e-4);
                let own = source.rgb / source.a;
                return vec4f(max(own + (own - around) * params.amount / 100.0, vec3f(0.0)) * source.a, source.a);
            }",
            ..FILTER
        },
        Simple {
            id: "core.pixelate",
            about: "Turns the picture into large squares",
            label: "Pixelate",
            settings: const { &[Setting::size("size", "Size", 24.0, 1.0, 400.0)] },
            reach: |v| v[0],
            // Each sample takes another place in the square, which averages it.
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                return input_image((floor(p / params.size) + random(ctx, 18u)) * params.size, ctx);
            }",
            ..FILTER
        },
        Simple {
            id: "core.chromaticAberration",
            about: "Pulls red and blue apart, like a cheap lens",
            label: "Chromatic Aberration",
            settings: const { &[Setting::slider("amount", "Amount", 8.0, 0.0, 100.0).hint("How far red and blue come apart at the edge of the page"), X, Y] },
            reach: |v| 8.0 * v[0],
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let middle = vec2f(params.x, params.y);
                let away = (p - middle) / max(length(middle), 1.0) * params.amount;
                let red = input_image(p - away, ctx);
                let green = input_image(p, ctx);
                let blue = input_image(p + away, ctx);
                return vec4f(red.r, green.g, blue.b, max(red.a, max(green.a, blue.a)));
            }",
            ..AROUND
        },
        Simple {
            id: "core.grain",
            about: "Adds the noise of film",
            label: "Film Grain",
            settings: const {
                &[
                    Setting::slider("amount", "Amount", 15.0, 0.0, 100.0),
                    Setting::size("size", "Size", 3.0, 1.0, 50.0),
                    Setting::switch("moves", "Changes each frame", true),
                ]
            },
            role: Role::PerLayer,
            kernel: change_color!(
                "let seed = u32(max(ctx.time, 0.0) * params.moves) + 3u;
                let grain = noise_at(p / params.size, seed) + noise_at(p / params.size * 1.9 + 7.3, seed + 90001u) - 1.0;
                c = from_display(to_display(c) + grain * 1.6 * params.amount / 100.0);"
            ),
            ..FILTER
        },
        Simple {
            id: "core.vignette",
            about: "Darkens the corners",
            label: "Vignette",
            settings: const {
                &[
                    AMOUNT,
                    Setting::slider("size", "Size", 70.0, 0.0, 200.0).hint("How far from the middle it starts"),
                    Setting::slider("softness", "Softness", 60.0, 1.0, 200.0),
                    Setting::color("color", "Color", BLACK),
                    X,
                    Y,
                ]
            },
            role: Role::PerLayer,
            kernel: change_color!(
                "let middle = vec2f(params.x, params.y);
                let away = length((p - middle) / max(abs(middle), vec2f(1.0))) / 1.4142136;
                let shade = smoothstep(params.size / 100.0, (params.size + params.softness) / 100.0, away);
                c = mix(c, params.color.rgb, shade * params.color.a * params.amount / 100.0);"
            ),
            ..AROUND
        },
    ]
    .into_iter()
    .map(Simple::ready)
}
