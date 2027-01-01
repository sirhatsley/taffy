//! Nodes that change where a picture shows: its opacity, by itself or by
//! another picture.

use studio_api::simple::{COLOR, FILTER, Simple, change_color};
use studio_api::{NodeType, Setting};

const SOFTNESS: Setting = Setting::slider("softness", "Softness", 10.0, 0.0, 100.0).hint("How gradually it goes from shown to hidden");
const QUALITY: Setting = Setting::count("quality", "Quality", 24.0, 8.0, 64.0).hint("More is smoother, and slower");

const LOCAL: Simple = Simple { group: "Matte", ..COLOR };
const AROUND: Simple = Simple { group: "Matte", ..FILTER };

pub fn all() -> impl Iterator<Item = Box<dyn NodeType>> {
    [
        Simple {
            id: "core.matteComposite",
            about: "Puts one picture over another only where a third one says so",
            label: "Matte Composite",
            matte: Some("Other"),
            settings: const {
                &[Setting::choice("mode", "Keep", &["Only inside the other", "Only outside the other", "Both, cut to the other", "Where just one is", "Both, this in front", "Both, this behind"])
                    .hint("What stays of the picture and the other one")]
            },
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let own = input_image(p, ctx);
                if (params.connected == 0.0) { return own; }
                let other = matte_image(p, ctx);
                let a = clamp(own.a, 0.0, 1.0);
                let b = clamp(other.a, 0.0, 1.0);
                switch u32(params.mode) {
                    case 0u: { return own * b; }
                    case 1u: { return own * (1.0 - b); }
                    case 2u: { return own * b + other * (1.0 - a); }
                    case 3u: { return own * (1.0 - b) + other * (1.0 - a); }
                    case 4u: { return own + other * (1.0 - a); }
                    default: { return other + own * (1.0 - b); }
                }
            }",
            ..AROUND
        },
        Simple {
            id: "core.setAlpha",
            about: "Makes a picture see-through by how bright another one is",
            label: "Set Opacity",
            matte: Some("Opacity from"),
            settings: const {
                &[
                    Setting::choice("goesBy", "Goes by", &["Lightness", "Opacity"]).hint("What of the other picture decides"),
                    Setting::switch("invert", "Invert", false),
                    Setting::switch("replace", "Replace", false).hint("Forgets the picture's own opacity, instead of keeping what was see-through"),
                ]
            },
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let own = input_image(p, ctx);
                if (params.connected == 0.0) { return own; }
                let other = matte_image(p, ctx);
                // What is empty counts as black.
                var shown = clamp(other.a, 0.0, 1.0);
                if (params.goesBy == 0.0) { shown = clamp(luminance(to_display(other.rgb)), 0.0, 1.0); }
                shown = mix(shown, 1.0 - shown, params.invert);
                if (params.replace == 0.0) { return own * shown; }
                return vec4f(own.rgb / max(own.a, 1e-4), 1.0) * shown;
            }",
            ..AROUND
        },
        Simple {
            id: "core.luminanceKey",
            about: "Makes dark or light parts see-through",
            label: "Luminance Key",
            settings: const {
                &[
                    Setting::slider("level", "Level", 20.0, 0.0, 100.0).hint("Darker places become see-through"),
                    SOFTNESS,
                    Setting::switch("invert", "Hide light places", false),
                ]
            },
            kernel: change_color!(
                "let level = params.level / 100.0;
                let soft = max(params.softness / 200.0, 1e-4);
                let keep = smoothstep(level - soft, level + soft, luminance(to_display(c)));
                opacity *= mix(keep, 1.0 - keep, params.invert);"
            ),
            ..LOCAL
        },
        Simple {
            id: "core.differenceKey",
            about: "Keeps only what differs from another picture",
            label: "Difference Key",
            matte: Some("Without it"),
            settings: const {
                &[
                    Setting::slider("tolerance", "Tolerance", 10.0, 0.0, 100.0).hint("How different a place has to be from the other picture to stay"),
                    SOFTNESS,
                    Setting::switch("invert", "Keep what is the same", false),
                ]
            },
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let own = input_image(p, ctx);
                if (params.connected == 0.0 || own.a <= 0.0) { return own; }
                let other = matte_image(p, ctx);
                let away = length(vec4f(to_display(own.rgb) - to_display(other.rgb), own.a - other.a));
                let edge = params.tolerance / 100.0;
                let keep = smoothstep(edge, edge + max(params.softness / 100.0, 1e-4), away);
                return own * mix(keep, 1.0 - keep, params.invert);
            }",
            ..AROUND
        },
        Simple {
            id: "core.growShrink",
            about: "Makes shapes a little fatter or thinner",
            label: "Grow/Shrink",
            settings: const { &[Setting::slider("amount", "Amount", 10.0, -100.0, 100.0).hint("Below 0 it shrinks"), QUALITY] },
            reach: |v| v[0].max(0.0),
            // Half of the places are as far away as it goes, and the others find
            // thin parts in between.
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let source = input_image(p, ctx);
                let grows = params.amount > 0.0;
                if (params.amount == 0.0 || grows && source.a >= 0.9999 || !grows && source.a <= 0.0) { return source; }
                let shift = random(ctx, 19u);
                let count = round(params.quality);
                var most = source;
                var least = source.a;
                for (var i = 0u; i < u32(count); i++) {
                    let part = f32(i) / count;
                    let away = abs(params.amount) * select(sqrt(fract(part * 2.0 + shift.y)), 1.0, i % 2u == 0u);
                    let angle = f32(i) * 2.3999632 + shift.x * 6.2831853;
                    let c = input_image(p + away * vec2f(cos(angle), sin(angle)), ctx);
                    if (c.a > most.a) { most = c; }
                    least = min(least, c.a);
                }
                if (grows) { return most; }
                return source / source.a * max(least, 0.0);
            }",
            ..AROUND
        },
        Simple {
            id: "core.feather",
            about: "Softens the edge of shapes, and leaves the inside sharp",
            label: "Feather",
            settings: const {
                &[
                    Setting::slider("radius", "Radius", 20.0, 0.0, 200.0),
                    Setting::choice("side", "Fades", &["Inside the edge", "On both sides"]),
                    QUALITY,
                ]
            },
            reach: |v| if v[1] > 0.0 { v[0] } else { 0.0 },
            // Only the edge gets soft, and what is inside stays sharp.
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let source = input_image(p, ctx);
                let both = params.side == 1.0;
                if (params.radius <= 0.0 || !both && source.a <= 0.0) { return source; }
                let shift = random(ctx, 20u);
                let count = round(params.quality);
                var sum = vec4f(0.0);
                for (var i = 0u; i < u32(count); i++) {
                    let away = sqrt((f32(i) + shift.x) / count) * params.radius;
                    let angle = f32(i) * 2.3999632 + shift.y * 6.2831853;
                    sum += input_image(p + away * vec2f(cos(angle), sin(angle)), ctx);
                }
                let around = sum.a / count;
                // Halfway around there is as much inside as outside.
                let shown = select(source.a * clamp(2.0 * around - 1.0, 0.0, 1.0), clamp(around, 0.0, 1.0), both);
                let own = select(sum.rgb / max(sum.a, 1e-4), source.rgb / max(source.a, 1e-4), source.a > 0.0);
                return vec4f(own, 1.0) * shown;
            }",
            ..AROUND
        },
    ]
    .into_iter()
    .map(Simple::ready)
}
