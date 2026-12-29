//! Nodes that change colors.

use super::simple::{COLOR, Simple, change_color};
use crate::{NodeType, Setting};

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
            label: "Invert",
            settings: const { &[AMOUNT] },
            kernel: change_color!("let d = to_display(c); c = from_display(mix(d, 1.0 - d, params.amount / 100.0));"),
            ..COLOR
        },
        Simple {
            id: "core.grayscale",
            label: "Grayscale",
            settings: const { &[AMOUNT] },
            kernel: change_color!("c = mix(c, vec3f(luminance(c)), params.amount / 100.0);"),
            ..COLOR
        },
        Simple {
            id: "core.sepia",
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
            label: "Color Override",
            settings: const { &[Setting::color("color", "Color", BLACK).hint("Everything gets this color. Its opacity stays"), AMOUNT] },
            kernel: change_color!("c = mix(c, params.color.rgb, params.color.a * params.amount / 100.0);"),
            ..COLOR
        },
        Simple {
            id: "core.colorScale",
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
            label: "Posterize",
            settings: const { &[Setting::slider("steps", "Steps", 5.0, 2.0, 32.0).hint("How many shades each of red, green and blue can have")] },
            kernel: change_color!("let last = round(params.steps) - 1.0; c = from_display(round(clamp(to_display(c), vec3f(0.0), vec3f(1.0)) * last) / last);"),
            ..COLOR
        },
        Simple {
            id: "core.threshold",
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
    ]
    .into_iter()
    .map(Simple::ready)
}
