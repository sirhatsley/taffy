//! Nodes that change colors.

use studio_api::simple::{COLOR, FILTER, Simple, change_color};
use studio_api::{NodeType, Setting};

/// In linear light, half gray on the screen.
const GRAY: [f32; 4] = [0.214, 0.214, 0.214, 1.0];
const WHITE: [f32; 4] = [1.0; 4];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

const AMOUNT: Setting = Setting::slider("amount", "Amount", 100.0, 0.0, 100.0);
const TOLERANCE: Setting = Setting::slider("tolerance", "Tolerance", 15.0, 0.0, 100.0).hint("How different a color can be and still count");
const SOFTNESS: Setting = Setting::slider("softness", "Softness", 5.0, 0.0, 100.0).hint("How gradually it stops past the tolerance");

pub fn all() -> impl Iterator<Item = Box<dyn NodeType>> {
    [
        Simple {
            id: "core.brightnessContrast",
            about: "Makes everything lighter or darker, and stronger or flatter",
            label: "Brightness/Contrast",
            settings: const {
                &[Setting::slider("brightness", "Brightness", 0.0, -100.0, 100.0), Setting::slider("contrast", "Contrast", 0.0, -100.0, 100.0)]
            },
            kernel: change_color!(
                "let slope = tan((min(params.contrast, 99.0) / 100.0 + 1.0) * 0.78539816);
                c = from_display(min((to_display(c) - 0.5) * slope + 0.5 + params.brightness / 100.0, vec3f(1.0)));"
            ),
            ..COLOR
        },
        Simple {
            id: "core.hueSaturation",
            about: "Turns colors around the wheel, and makes them stronger or paler",
            label: "Hue/Saturation",
            settings: const {
                &[
                    Setting::slider("hue", "Hue", 0.0, -180.0, 180.0),
                    Setting::slider("saturation", "Saturation", 100.0, 0.0, 200.0),
                    Setting::slider("lightness", "Lightness", 0.0, -100.0, 100.0),
                ]
            },
            // The hue turns around the axis of grays.
            kernel: change_color!(
                "var d = to_display(c);
                let turn = radians(params.hue);
                let axis = vec3f(0.57735027);
                d = d * cos(turn) + cross(axis, d) * sin(turn) + axis * dot(axis, d) * (1.0 - cos(turn));
                d = mix(vec3f(luminance(d)), d, params.saturation / 100.0);
                let light = params.lightness / 100.0;
                d = mix(d, vec3f(step(0.0, light)), abs(light));
                c = from_display(d);"
            ),
            ..COLOR
        },
        Simple {
            id: "core.exposure",
            about: "Changes the light as a camera would",
            label: "Exposure/Gamma",
            settings: const {
                &[
                    Setting::slider("exposure", "Exposure", 0.0, -6.0, 6.0).hint("Each step doubles or halves the light"),
                    Setting::size("gamma", "Gamma", 1.0, 0.1, 5.0).hint("More brightens the middle, and leaves black and white"),
                ]
            },
            kernel: change_color!("c = pow(max(c * exp2(params.exposure), vec3f(0.0)), vec3f(1.0 / params.gamma));"),
            ..COLOR
        },
        Simple {
            id: "core.levels",
            about: "Sets what counts as black and as white",
            label: "Levels",
            settings: const {
                &[
                    Setting::slider("black", "Black", 0.0, 0.0, 100.0).hint("Everything darker than this becomes black"),
                    Setting::size("middle", "Middle", 1.0, 0.1, 10.0).hint("More makes the middle lighter"),
                    Setting::slider("white", "White", 100.0, 0.0, 100.0).hint("Everything lighter than this becomes white"),
                    Setting::slider("lowest", "Darkest result", 0.0, 0.0, 100.0),
                    Setting::slider("highest", "Lightest result", 100.0, 0.0, 100.0),
                ]
            },
            kernel: change_color!(
                "let range = max(params.white - params.black, 0.1) / 100.0;
                let d = clamp((to_display(c) - params.black / 100.0) / range, vec3f(0.0), vec3f(1.0));
                c = from_display(mix(vec3f(params.lowest), vec3f(params.highest), pow(d, vec3f(1.0 / params.middle))) / 100.0);"
            ),
            ..COLOR
        },
        Simple {
            id: "core.colorBalance",
            about: "Tints shadows, middle tones and light parts separately",
            label: "Color Balance",
            settings: const {
                &[
                    Setting::color("shadows", "Shadows", GRAY).hint("What dark parts lean to. Gray changes nothing"),
                    Setting::color("midtones", "Midtones", GRAY).hint("What the middle leans to. Gray changes nothing"),
                    Setting::color("highlights", "Highlights", GRAY).hint("What light parts lean to. Gray changes nothing"),
                    AMOUNT,
                ]
            },
            kernel: change_color!(
                "let d = to_display(c);
                let light = clamp(luminance(d), 0.0, 1.0);
                let dark = (1.0 - light) * (1.0 - light);
                let bright = light * light;
                let shift = dark * to_display(params.shadows.rgb) + bright * to_display(params.highlights.rgb)
                    + (1.0 - dark - bright) * to_display(params.midtones.rgb) - to_display(vec3f(0.214));
                c = from_display(d + shift * params.amount / 100.0);"
            ),
            ..COLOR
        },
        Simple {
            id: "core.temperature",
            about: "Makes colors warmer or cooler",
            label: "Temperature",
            settings: const {
                &[
                    Setting::slider("warmth", "Warmth", 0.0, -100.0, 100.0).hint("From blue to orange"),
                    Setting::slider("tint", "Tint", 0.0, -100.0, 100.0).hint("From green to magenta"),
                ]
            },
            // The light stays about as strong.
            kernel: change_color!(
                "let warm = params.warmth / 100.0;
                let tint = params.tint / 100.0;
                let gain = exp2(vec3f(0.6 * warm + 0.25 * tint, -0.4 * tint, -0.9 * warm + 0.25 * tint));
                let before = luminance(c);
                c *= gain;
                c *= before / max(luminance(c), 1e-5);"
            ),
            ..COLOR
        },
        Simple {
            id: "core.invert",
            about: "Turns colors into their opposites",
            label: "Invert",
            settings: const { &[AMOUNT] },
            kernel: change_color!("let d = to_display(c); c = from_display(mix(d, 1.0 - d, params.amount / 100.0));"),
            ..COLOR
        },
        Simple {
            id: "core.grayscale",
            about: "Takes the color away",
            label: "Grayscale",
            settings: const { &[AMOUNT] },
            kernel: change_color!("c = mix(c, vec3f(luminance(c)), params.amount / 100.0);"),
            ..COLOR
        },
        Simple {
            id: "core.sepia",
            about: "Looks like an old photograph",
            label: "Sepia",
            settings: const { &[AMOUNT] },
            kernel: change_color!(
                "let d = to_display(c);
                let brown = vec3f(dot(d, vec3f(0.393, 0.769, 0.189)), dot(d, vec3f(0.349, 0.686, 0.168)), dot(d, vec3f(0.272, 0.534, 0.131)));
                c = from_display(mix(d, min(brown, vec3f(1.0)), params.amount / 100.0));"
            ),
            ..COLOR
        },
        Simple {
            id: "core.tint",
            about: "Colors dark and light parts with two colors",
            label: "Tint",
            settings: const { &[Setting::color("color", "Color", [0.8, 0.25, 0.05, 1.0]), AMOUNT] },
            // Dark stays dark and white stays white, like a colored light.
            kernel: change_color!(
                "let light = clamp(luminance(to_display(c)), 0.0, 1.0);
                let color = to_display(params.color.rgb);
                let tinted = select(mix(color, vec3f(1.0), 2.0 * light - 1.0), color * 2.0 * light, light < 0.5);
                c = mix(c, from_display(tinted), params.color.a * params.amount / 100.0);"
            ),
            ..COLOR
        },
        Simple {
            id: "core.colorOverride",
            about: "Paints everything in one color",
            label: "Color Override",
            settings: const { &[Setting::color("color", "Color", BLACK).hint("Everything gets this color. Its opacity stays"), AMOUNT] },
            kernel: change_color!("c = mix(c, params.color.rgb, params.color.a * params.amount / 100.0);"),
            ..COLOR
        },
        Simple {
            id: "core.colorScale",
            about: "Multiplies red, green, blue and alpha",
            label: "Color Scale",
            settings: const {
                &[
                    Setting::slider("red", "Red", 100.0, 0.0, 400.0),
                    Setting::slider("green", "Green", 100.0, 0.0, 400.0),
                    Setting::slider("blue", "Blue", 100.0, 0.0, 400.0),
                    Setting::slider("alpha", "Opacity", 100.0, 0.0, 100.0),
                ]
            },
            kernel: change_color!("c *= vec3f(params.red, params.green, params.blue) / 100.0; opacity *= params.alpha / 100.0;"),
            ..COLOR
        },
        Simple {
            id: "core.posterize",
            about: "Leaves only a few steps of each color",
            label: "Posterize",
            settings: const { &[Setting::slider("steps", "Steps", 5.0, 2.0, 32.0).hint("How many shades each of red, green and blue can have")] },
            kernel: change_color!("let last = round(params.steps) - 1.0; c = from_display(round(clamp(to_display(c), vec3f(0.0), vec3f(1.0)) * last) / last);"),
            ..COLOR
        },
        Simple {
            id: "core.threshold",
            about: "Turns everything black or white",
            label: "Threshold",
            settings: const {
                &[
                    Setting::slider("level", "Level", 50.0, 0.0, 100.0),
                    SOFTNESS,
                    Setting::color("dark", "Dark", BLACK),
                    Setting::color("light", "Light", WHITE),
                ]
            },
            kernel: change_color!(
                "let level = params.level / 100.0;
                let soft = max(params.softness / 200.0, 1e-4);
                let color = mix(params.dark, params.light, smoothstep(level - soft, level + soft, luminance(to_display(c))));
                c = color.rgb;
                opacity *= color.a;"
            ),
            ..COLOR
        },
        Simple {
            id: "core.gradientMap",
            about: "Colors by brightness, from one color to another",
            label: "Gradient Map",
            settings: const {
                &[
                    Setting::color("dark", "Dark", [0.02, 0.01, 0.08, 1.0]),
                    Setting::color("middle", "Middle", [0.6, 0.08, 0.12, 1.0]),
                    Setting::color("light", "Light", [1.0, 0.85, 0.45, 1.0]),
                    Setting::slider("balance", "Balance", 50.0, 1.0, 99.0).hint("How light something has to be to get the middle color"),
                    AMOUNT,
                ]
            },
            kernel: change_color!(
                "let light = clamp(luminance(to_display(c)), 0.0, 1.0);
                let half = params.balance / 100.0;
                let low = mix(to_display(params.dark.rgb), to_display(params.middle.rgb), light / half);
                let high = mix(to_display(params.middle.rgb), to_display(params.light.rgb), (light - half) / (1.0 - half));
                c = mix(c, from_display(select(high, low, light < half)), params.amount / 100.0);"
            ),
            ..COLOR
        },
        Simple {
            id: "core.replaceColor",
            about: "Swaps one color for another",
            label: "Replace Color",
            settings: const {
                &[
                    Setting::color("find", "Find", [0.8, 0.05, 0.05, 1.0]),
                    Setting::color("other", "Replace with", [0.05, 0.2, 0.8, 1.0]),
                    TOLERANCE,
                    SOFTNESS,
                ]
            },
            kernel: change_color!(
                "let away = distance(to_display(c), to_display(params.find.rgb));
                let edge = params.tolerance / 100.0;
                let keep = smoothstep(edge, edge + max(params.softness / 100.0, 1e-4), away);
                c = mix(params.other.rgb, c, keep);
                opacity *= mix(params.other.a, 1.0, keep);"
            ),
            ..COLOR
        },
        Simple {
            id: "core.colorKey",
            about: "Makes one color see-through",
            label: "Color Key",
            settings: const {
                &[
                    Setting::color("color", "Color", [0.02, 0.6, 0.05, 1.0]).hint("What becomes see-through, such as a green screen"),
                    TOLERANCE,
                    SOFTNESS,
                    Setting::switch("invert", "Keep only this color", false),
                ]
            },
            kernel: change_color!(
                "let away = distance(to_display(c), to_display(params.color.rgb));
                let edge = params.tolerance / 100.0;
                let keep = smoothstep(edge, edge + max(params.softness / 100.0, 1e-4), away);
                opacity *= mix(keep, 1.0 - keep, params.invert);"
            ),
            ..COLOR
        },
        Simple {
            id: "core.colorRamp",
            about: "Colors by brightness, with several colors",
            label: "Color Ramp",
            settings: const {
                &[
                    Setting::choice("goesBy", "Goes by", &["Lightness", "Opacity"]).hint("What decides which color a place gets"),
                    Setting::choice("between", "Between colors", &["Even", "Smooth", "Steps"]),
                    Setting::color("color1", "Color 1", [0.01, 0.01, 0.05, 1.0]),
                    Setting::slider("at1", "Place 1", 0.0, 0.0, 100.0),
                    Setting::color("color2", "Color 2", [0.2, 0.02, 0.2, 1.0]),
                    Setting::slider("at2", "Place 2", 25.0, 0.0, 100.0),
                    Setting::color("color3", "Color 3", [0.75, 0.08, 0.1, 1.0]),
                    Setting::slider("at3", "Place 3", 50.0, 0.0, 100.0),
                    Setting::color("color4", "Color 4", [1.0, 0.45, 0.08, 1.0]),
                    Setting::slider("at4", "Place 4", 75.0, 0.0, 100.0),
                    Setting::color("color5", "Color 5", [1.0, 0.95, 0.7, 1.0]),
                    Setting::slider("at5", "Place 5", 100.0, 0.0, 100.0),
                    AMOUNT,
                ]
            },
            kernel: "
            fn onto(before: vec4f, color: vec4f, x: f32, from_place: f32, to_place: f32, between: f32) -> vec4f {
                var t = clamp((x - from_place) / max(to_place - from_place, 1e-3), 0.0, 1.0);
                if (between == 1.0) { t = t * t * (3.0 - 2.0 * t); }
                if (between == 2.0) { t = step(to_place, x); }
                return mix(before, vec4f(to_display(color.rgb), color.a), t);
            }
            fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let source = input_image(p, ctx);
                if (source.a <= 0.0) { return source; }
                let own = source.rgb / source.a;
                let by_light = params.goesBy == 0.0;
                let x = 100.0 * clamp(select(source.a, luminance(to_display(own)), by_light), 0.0, 1.0);
                var c = vec4f(to_display(params.color1.rgb), params.color1.a);
                c = onto(c, params.color2, x, params.at1, params.at2, params.between);
                c = onto(c, params.color3, x, params.at2, params.at3, params.between);
                c = onto(c, params.color4, x, params.at3, params.at4, params.between);
                c = onto(c, params.color5, x, params.at4, params.at5, params.between);
                let amount = params.amount / 100.0;
                let opacity = mix(source.a, c.a * select(1.0, source.a, by_light), amount);
                return vec4f(mix(own, from_display(c.rgb), amount) * opacity, opacity);
            }",
            ..COLOR
        },
        Simple {
            id: "core.toneMap",
            about: "Fits very bright colors onto a normal screen",
            label: "Tone Map",
            settings: const {
                &[
                    Setting::choice("curve", "Curve", &["Filmic", "Gentle", "Soft limit"]).hint("How light that is too strong for the screen fades to white"),
                    Setting::slider("exposure", "Exposure", 0.0, -6.0, 6.0).hint("Each step doubles or halves the light"),
                    Setting::size("white", "White", 4.0, 1.0, 32.0).hint("For Gentle: how strong a light has to be to become white"),
                    AMOUNT,
                ]
            },
            kernel: change_color!(
                "let x = c * exp2(params.exposure);
                var mapped = clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3f(0.0), vec3f(1.0));
                if (params.curve == 1.0) {
                    let light = luminance(x);
                    mapped = x * (1.0 + light / (params.white * params.white)) / (1.0 + light);
                }
                if (params.curve == 2.0) {
                    mapped = select(1.0 - 0.3 * exp(-(x - 0.7) / 0.3), x, x < vec3f(0.7));
                }
                c = mix(c, mapped, params.amount / 100.0);"
            ),
            ..COLOR
        },
        Simple {
            id: "core.splitToning",
            about: "One color for the shadows, and one for the light parts",
            label: "Split Toning",
            settings: const {
                &[
                    Setting::color("shadows", "Shadows", [0.02, 0.2, 0.3, 1.0]).hint("What dark parts lean to"),
                    Setting::color("highlights", "Highlights", [1.0, 0.5, 0.15, 1.0]).hint("What light parts lean to"),
                    Setting::slider("balance", "Balance", 0.0, -100.0, 100.0).hint("More counts more places as light"),
                    Setting::slider("amount", "Amount", 40.0, 0.0, 100.0),
                ]
            },
            // Only the hue changes, and the lightness stays.
            kernel: change_color!(
                "let d = to_display(c);
                let light = clamp(luminance(d) + params.balance / 200.0, 0.0, 1.0);
                let tone = mix(to_display(params.shadows.rgb), to_display(params.highlights.rgb), smoothstep(0.2, 0.8, light));
                let strength = params.amount / 100.0 * 4.0 * clamp(luminance(d), 0.0, 1.0) * (1.0 - clamp(luminance(d), 0.0, 1.0));
                c = from_display(max(d + (tone - luminance(tone)) * strength, vec3f(0.0)));"
            ),
            ..COLOR
        },
        Simple {
            id: "core.vibrance",
            about: "Makes pale colors stronger, and leaves strong ones alone",
            label: "Vibrance",
            settings: const {
                &[Setting::slider("vibrance", "Vibrance", 0.0, -100.0, 100.0).hint("Makes dull colors stronger, and leaves strong ones alone")]
            },
            kernel: change_color!(
                "let d = to_display(c);
                let most = max(d.r, max(d.g, d.b));
                let strong = (most - min(d.r, min(d.g, d.b))) / max(most, 1e-4);
                let more = params.vibrance / 100.0 * (1.0 - strong) * select(1.0, 1.5, params.vibrance > 0.0);
                c = from_display(max(mix(vec3f(luminance(d)), d, 1.0 + more), vec3f(0.0)));"
            ),
            ..COLOR
        },
        Simple {
            id: "core.channelMixer",
            about: "Makes each of red, green and blue from the others",
            label: "Channel Mixer",
            settings: const {
                &[
                    Setting::slider("redRed", "Red: red", 100.0, -200.0, 200.0).hint("How much of the red goes into the red"),
                    Setting::slider("redGreen", "Red: green", 0.0, -200.0, 200.0),
                    Setting::slider("redBlue", "Red: blue", 0.0, -200.0, 200.0),
                    Setting::slider("greenRed", "Green: red", 0.0, -200.0, 200.0).hint("How much of the red goes into the green"),
                    Setting::slider("greenGreen", "Green: green", 100.0, -200.0, 200.0),
                    Setting::slider("greenBlue", "Green: blue", 0.0, -200.0, 200.0),
                    Setting::slider("blueRed", "Blue: red", 0.0, -200.0, 200.0).hint("How much of the red goes into the blue"),
                    Setting::slider("blueGreen", "Blue: green", 0.0, -200.0, 200.0),
                    Setting::slider("blueBlue", "Blue: blue", 100.0, -200.0, 200.0),
                ]
            },
            kernel: change_color!(
                "c = vec3f(dot(c, vec3f(params.redRed, params.redGreen, params.redBlue)), dot(c, vec3f(params.greenRed, params.greenGreen, params.greenBlue)),
                    dot(c, vec3f(params.blueRed, params.blueGreen, params.blueBlue))) / 100.0;"
            ),
            ..COLOR
        },
        Simple {
            id: "core.dither",
            about: "Few colors, with a pattern of dots in between",
            label: "Dither",
            settings: const {
                &[
                    Setting::choice("pattern", "Pattern", &["Grid", "Random"]),
                    Setting::size("size", "Size", 4.0, 1.0, 50.0),
                    Setting::count("steps", "Steps", 2.0, 2.0, 16.0).hint("How many shades there are, not counting the pattern"),
                    Setting::switch("two", "Two colors", false).hint("Uses the colors below instead of its own"),
                    Setting::color("dark", "Dark", BLACK),
                    Setting::color("light", "Light", WHITE),
                ]
            },
            kernel: "
            // From 0 to 1, spread evenly over 8 by 8 cells.
            fn grid(cell: vec2u) -> f32 {
                let x = cell.x ^ cell.y;
                var place = 0u;
                for (var i = 0u; i < 3u; i++) {
                    place |= ((x >> i) & 1u) << (5u - 2u * i);
                    place |= ((cell.y >> i) & 1u) << (4u - 2u * i);
                }
                return (f32(place) + 0.5) / 64.0;
            }
            fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let source = input_image(p, ctx);
                if (source.a <= 0.0) { return source; }
                let cell = floor(p / params.size);
                let limit = select(random_at(cell, 5u).x, grid(vec2u(vec2i(cell) & vec2i(7))), params.pattern == 0.0);
                let last = round(params.steps) - 1.0;
                var d = clamp(to_display(source.rgb / source.a), vec3f(0.0), vec3f(1.0));
                if (params.two > 0.0) { d = vec3f(luminance(d)); }
                d = min(floor(d * last + limit), vec3f(last)) / last;
                if (params.two > 0.0) {
                    let color = mix(params.dark, params.light, d.x);
                    return vec4f(color.rgb, 1.0) * color.a * source.a;
                }
                return vec4f(from_display(d) * source.a, source.a);
            }",
            ..COLOR
        },
        Simple {
            id: "core.halftone",
            about: "Dots like in a printed comic",
            label: "Halftone",
            group: "Color",
            settings: const {
                &[
                    Setting::choice("ink", "Ink", &["One color", "Its own colors", "Four inks"]).hint("Four inks prints like a magazine, with cyan, magenta, yellow and black"),
                    Setting::choice("shape", "Shape", &["Dots", "Lines", "Squares"]),
                    Setting::size("size", "Size", 14.0, 2.0, 200.0),
                    Setting::slider("angle", "Angle", 45.0, -180.0, 180.0),
                    Setting::color("color", "Ink color", BLACK),
                    Setting::color("paper", "Paper", WHITE).hint("Between the dots. It can be see-through"),
                ]
            },
            // Each dot goes by the color in its middle.
            kernel: "
            fn turned(p: vec2f, angle: f32) -> vec2f {
                return vec2f(p.x * cos(angle) - p.y * sin(angle), p.x * sin(angle) + p.y * cos(angle));
            }
            // Whether there is ink, for how dark something is, away from the middle of a cell.
            fn inked(away: vec2f, dark: f32, shape: f32) -> f32 {
                if (shape == 1.0) { return step(abs(away.y), dark / 2.0); }
                if (shape == 2.0) { return step(max(abs(away.x), abs(away.y)), sqrt(dark) / 2.0); }
                // As much of the cell as it is dark, and all of it for black.
                return step(length(away), sqrt(dark) * mix(0.5642, 0.7072, smoothstep(0.7, 1.0, dark)));
            }
            fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let source = input_image(p, ctx);
                if (source.a <= 0.0) { return source; }
                let four = params.ink == 2.0;
                var shown = vec4f(params.paper.rgb, 1.0) * params.paper.a;
                for (var i = 0u; i < select(1u, 4u, four); i++) {
                    let turn = radians(params.angle + select(0.0, vec4f(-30.0, 30.0, -45.0, 0.0)[i], four));
                    let q = turned(p, -turn) / params.size;
                    let middle = floor(q) + 0.5;
                    var c = input_image(turned(middle * params.size, turn), ctx);
                    // At the edge the middle can be outside.
                    if (c.a < 0.01) { c = source; }
                    let own = c.rgb / c.a;
                    let d = clamp(to_display(own), vec3f(0.0), vec3f(1.0));
                    if (four) {
                        let black = 1.0 - max(d.r, max(d.g, d.b));
                        let inks = vec4f((1.0 - d - black) / max(1.0 - black, 1e-4), black);
                        let tint = array<vec3f, 4>(vec3f(0.0, 0.6, 0.85), vec3f(0.85, 0.0, 0.3), vec3f(1.0, 0.85, 0.0), vec3f(0.01));
                        let on = inked(q - middle, inks[i], params.shape);
                        // Inks darken the paper, and cover it where it is see-through.
                        let paper = shown.rgb + (1.0 - shown.a);
                        shown = mix(shown, vec4f(paper * tint[i], 1.0), on);
                    } else {
                        let on = inked(q - middle, 1.0 - luminance(d), params.shape);
                        let ink = select(vec4f(params.color.rgb, 1.0) * params.color.a, vec4f(own, 1.0), params.ink == 1.0);
                        shown = mix(shown, ink + shown * (1.0 - ink.a), on);
                    }
                }
                return shown * source.a;
            }",
            ..FILTER
        },
    ]
    .into_iter()
    .map(Simple::ready)
}
