//! What a brush makes of a line.
//!
//! A stroke is a Bézier curve with a width at each point. It can also have a
//! `brush`: the settings of the brush that drew it, as far as they aren't the
//! usual ones. This turns both into something to sample, whenever the drawing
//! changes, so the same line can get another brush later. There are two kinds:
//!
//! * a **line** covers everything that a flat or round nib passes over;
//! * **stamps** are placed along the line. They are shapes made of curves.
//!
//! Edges, bristles and grain are formulas that a sample works out for itself.
//! Nothing here has a resolution. `studio_brush_color` in `host.wgsl` and
//! [`color_at`] below are the same calculation. A test in
//! `studio-render/tests/brushes.rs` compares them.
//!
//! The rows of such a shape are its curves, then one more row for each curve,
//! then [`HEAD`] rows for the whole shape, then the curves of the stamp.

use crate::node::{Input, Setting};
use crate::shape::{Curve, Kind, Shape, cubic, quadratics};
use crate::tips::{self, TIPS};
use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};
use studio_model::json::{Object, Value};
use studio_model::{Stroke, StrokePoint};

/// Rows about the whole shape.
const HEAD: usize = 5;
/// The most stamps on one stroke. With more, they get further apart.
const MOST: f32 = 5000.0;
/// Stamps on a thin part are as far apart as if it was this wide, as a part of
/// the full width.
const THIN: f32 = 0.05;

pub const GRAINS: [&str; 11] = ["None", "Paper", "Canvas", "Chalk", "Speckle", "Fibers", "Dots", "Lines", "Crosshatch", "Streaks", "Marble"];
const STREAKS: usize = 9;
const MARBLE: usize = 10;

pub const TIP: &[Setting] = &[
    Setting::choice("tip", "Shape", &TIPS).hint("What the brush leaves behind. \"Line\" covers the whole line, and everything else is stamped along it"),
    Setting::slider("roundness", "Roundness", 100.0, 5.0, 100.0).hint("Lower values make a flat nib, like that of a calligraphy pen, or a flatter stamp"),
    Setting::slider("angle", "Angle", 0.0, -180.0, 180.0).hint("How the nib or the stamp is turned, in degrees"),
    Setting::slider("softness", "Softness", 0.0, 0.0, 100.0).hint("How far the edge fades out. For lines and dots"),
    Setting::switch("flat", "Flat ends", false).hint("Cuts the ends of a line straight, instead of round"),
];
pub const STAMPS: &[Setting] = &[
    Setting::size("spacing", "Spacing", 60.0, 5.0, 1000.0).hint("From one stamp to the next, as a percentage of the width"),
    Setting::count("count", "Count", 1.0, 1.0, 16.0).hint("How many stamps there are at each place"),
    Setting::slider("scatter", "Scatter", 0.0, 0.0, 500.0).hint("How far stamps stray from the line, as a percentage of the width"),
    Setting::slider("flow", "Flow", 100.0, 1.0, 100.0).hint("How strong each stamp is"),
    Setting::switch("build", "Build up", false).hint("Stamps on top of each other get stronger, as with an airbrush"),
    Setting::switch("follow", "Follow the line", true).hint("Turns stamps in the direction of the line"),
    Setting::slider("sizeJitter", "Vary size", 0.0, 0.0, 100.0),
    Setting::slider("angleJitter", "Vary angle", 0.0, 0.0, 100.0),
    Setting::slider("flowJitter", "Vary flow", 0.0, 0.0, 100.0),
];
pub const EDGE: &[Setting] = &[
    Setting::slider("rough", "Roughness", 0.0, 0.0, 100.0).hint("How uneven the edge is, as with ink on rough paper"),
    Setting::size("roughSize", "Bump size", 25.0, 2.0, 300.0).hint("How large the bumps are, as a percentage of the width"),
    Setting::slider("wet", "Wet edge", 0.0, 0.0, 100.0).hint("Paint that gathers at the edge, as with watercolor. For lines and dots"),
];
pub const BRISTLES: &[Setting] = &[
    Setting::count("bristles", "Bristles", 0.0, 0.0, 80.0).hint("Splits a line into this many hairs. 0 leaves it whole"),
    Setting::slider("gaps", "Gaps", 35.0, 0.0, 100.0).hint("How thin the hairs are"),
    Setting::slider("dry", "Dryness", 30.0, 0.0, 100.0).hint("How often a hair runs out of paint"),
];
pub const GRAIN: &[Setting] = &[
    Setting::choice("grain", "Grain", &GRAINS).hint("The surface that the brush rubs over. \"Streaks\" goes along the line"),
    Setting::size("grainSize", "Grain size", 6.0, 0.5, 200.0),
    Setting::slider("grainDepth", "Depth", 60.0, 0.0, 100.0).hint("How much of the paint the grain takes away. A light touch loses more"),
    Setting::slider("contrast", "Contrast", 70.0, 0.0, 100.0).hint("How hard the edges of the grain are"),
    Setting::switch("grainMoves", "New for each stroke", false).hint("Puts the grain somewhere else for each stroke, so it is alive when drawings change. Otherwise it stays on the page like paper"),
];
pub const COLORS: &[Setting] = &[
    Setting::slider("hue", "Vary hue", 0.0, 0.0, 100.0).hint("Changes the hue of each stamp, or of each stroke for lines"),
    Setting::slider("light", "Vary lightness", 0.0, 0.0, 100.0).hint("Changes how light each stamp is, or each stroke for lines"),
];
pub const OPACITY: Setting = Setting::slider("opacity", "Opacity", 100.0, 1.0, 100.0).hint("How strong the whole stroke is. It doesn't add up where a stroke crosses itself");
pub const FAINTEST: Setting =
    Setting::slider("faintest", "Faintest", 100.0, 0.0, 100.0).hint("How strong the lightest touch is, as a percentage of full pressure. At 100, pressure doesn't change the opacity");

/// Everything that is saved with a stroke.
fn settings() -> impl Iterator<Item = &'static Setting> {
    const ALONE: &[Setting] = &[OPACITY, FAINTEST];
    [ALONE, TIP, STAMPS, EDGE, BRISTLES, GRAIN, COLORS].into_iter().flatten()
}

fn find<'a>(values: &'a Object, name: &str) -> Option<&'a Value> {
    values.iter().find(|(key, _)| key == name).map(|(_, v)| v)
}

/// Whether a value is the one that a setting starts with.
fn is_default(setting: &Setting, value: &Value) -> bool {
    match setting.input {
        Input::Number { default, .. } => value.as_float().is_ok_and(|n| n == default),
        Input::Switch { default } => value.as_bool() == Ok(default),
        Input::Choice { options } => value.as_str().is_ok_and(|v| options.first() == Some(&v)),
        _ => false,
    }
}

/// Things that are saved besides the settings.
const FULL: &str = "full";
const LEAST: &str = "least";
const SEED: &str = "seed";
const START: &str = "start";

/// What to save on a stroke that is drawn with these settings of a tool. Nothing
/// if it is only a round line, which is much quicker to draw.
///
/// `full` is the width at full pressure in the drawing, `least` how wide the
/// lightest touch is as a part of that, and `scale` how much larger things are in
/// the drawing than in the picture.
pub fn save(values: &Object, full: f32, least: f32, scale: f32, seed: u32) -> Object {
    let mut out: Object = settings().filter_map(|s| Some((s, find(values, s.name)?))).filter(|(s, v)| !is_default(s, v)).map(|(s, v)| (s.name.to_string(), v.clone())).collect();
    if out.is_empty() {
        return out;
    }
    if find(&out, "grain").is_some() {
        let size = number(&out, "grainSize") * scale;
        out.retain(|(key, _)| key != "grainSize");
        out.push(("grainSize".into(), Value::float(size)));
    }
    out.push((FULL.into(), Value::float(full)));
    out.push((LEAST.into(), Value::float(least)));
    out.push((SEED.into(), Value::int(i64::from(seed & 0xff_ffff))));
    out
}

/// The settings that a stroke was drawn with, for a tool. The opposite of
/// [`save`]: this has a value for everything that `save` could keep.
pub fn load(stroke: &Stroke, scale: f32) -> Object {
    let default = |s: &Setting| match s.input {
        Input::Number { default, .. } => Value::float(default),
        Input::Switch { default } => Value::Bool(default),
        Input::Choice { options } => Value::text(options[0]),
        _ => Value::Null,
    };
    let mut out: Object = settings().map(|s| (s.name.to_string(), find(&stroke.brush, s.name).cloned().unwrap_or_else(|| default(s)))).collect();
    if find(&stroke.brush, "grainSize").is_some()
        && let Some((_, size)) = out.iter_mut().find(|(key, _)| key == "grainSize")
    {
        *size = Value::float(number(&stroke.brush, "grainSize") / scale);
    }
    let round = |n: f32| (n * 10.0).round() / 10.0;
    out.push(("size".into(), Value::float(round(full(stroke) / scale))));
    if let Some(least) = find(&stroke.brush, LEAST).and_then(|v| v.as_float().ok()) {
        out.push(("lightest".into(), Value::float(round(least * 100.0))));
    }
    out
}

/// A saved number, or the default of its setting.
fn number(brush: &Object, name: &str) -> f32 {
    let saved = find(brush, name).and_then(|v| v.as_float().ok());
    let range = || settings().find(|s| s.name == name).map(|s| s.input);
    match (saved, range()) {
        // What is saved can be anything, but has to be drawn.
        (Some(n), Some(Input::Number { min, max, .. })) if name != "grainSize" => n.clamp(min, max),
        (Some(n), _) if n.is_finite() => n,
        (_, Some(Input::Number { default, .. })) => default,
        _ => 0.0,
    }
}
fn switch(brush: &Object, name: &str) -> bool {
    let default = || settings().find(|s| s.name == name).is_some_and(|s| s.input == Input::Switch { default: true });
    find(brush, name).and_then(|v| v.as_bool().ok()).unwrap_or_else(default)
}
fn choice(brush: &Object, name: &str, options: &[&str]) -> usize {
    let saved = find(brush, name).and_then(|v| v.as_str().ok());
    options.iter().position(|o| Some(*o) == saved).unwrap_or(0)
}

/// Makes a stroke wider, and everything along with it that has a size.
pub fn widen(stroke: &mut Stroke, factor: f32) {
    match &mut stroke.pencil {
        Some(width) => *width *= factor,
        None => stroke.points.iter_mut().for_each(|p| p.width *= factor),
    }
    for (_, value) in stroke.brush.iter_mut().filter(|(key, _)| [FULL, "grainSize"].contains(&&**key)) {
        if let Ok(n) = value.as_float() {
            *value = Value::float(n * factor);
        }
    }
}

/// The width at full pressure.
pub fn full(stroke: &Stroke) -> f32 {
    let saved = find(&stroke.brush, FULL).and_then(|v| v.as_float().ok()).filter(|n| *n > 0.0);
    saved.or(stroke.pencil).unwrap_or_else(|| stroke.points.iter().map(|p| p.width).fold(0.0, f32::max)).max(1e-3)
}

/// How far a stroke comes along its brush from its first point on: its length as
/// a multiple of the full width, and the number of stamps.
fn start(brush: &Object) -> [f32; 2] {
    let saved = find(brush, START).and_then(|v| v.as_array().ok()).unwrap_or_default();
    [0, 1].map(|i| saved.get(i).and_then(|n| n.as_float().ok()).filter(|n| n.is_finite()).unwrap_or(0.0))
}

/// The brush for the rest of a stroke, after the part with these points is gone.
/// Everything that is left stays where it was.
pub fn after(stroke: &Stroke, gone: &[StrokePoint]) -> Object {
    let mut brush = stroke.brush.clone();
    if brush.is_empty() || gone.len() < 2 {
        return brush;
    }
    let mut at = start(&brush);
    walk(&Stroke { points: gone.to_vec(), ..stroke.clone() }, full(stroke), number(&brush, "spacing") / 100.0, |step| {
        at = [at[0] + step.length / full(stroke), at[1] + step.stamps];
    });
    brush.retain(|(key, _)| key != START);
    brush.push((START.into(), Value::Array(at.map(Value::float).to_vec())));
    brush
}

/// Eight numbers from 0 to 1 that always are the same for these.
fn random(seed: u32, index: u32, more: u32) -> [f32; 8] {
    // Each takes eight steps, so none of them comes twice.
    let mut n = (u64::from(seed) << 32 | u64::from(index)).wrapping_add(8 * u64::from(more)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    std::array::from_fn(|_| {
        n = n.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = n;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    })
}

type P = [f32; 2];

fn on(c: &Curve, t: f32) -> P {
    let s = 1.0 - t;
    [0, 1].map(|i| s * s * c[i] + 2.0 * s * t * c[i + 2] + t * t * c[i + 4])
}
/// The direction of a curve. A curve that starts or ends with no speed gets the
/// direction to its other end.
fn way(c: &Curve, t: f32) -> P {
    let d = [0, 1].map(|i| (1.0 - t) * (c[i + 2] - c[i]) + t * (c[i + 4] - c[i + 2]));
    let d = if d[0].hypot(d[1]) > 1e-6 { d } else { [c[4] - c[0], c[5] - c[1]] };
    let n = d[0].hypot(d[1]);
    if n > 0.0 { [d[0] / n, d[1] / n] } else { [1.0, 0.0] }
}
fn length(c: &Curve) -> f32 {
    let mut last = [c[0], c[1]];
    (1..=8).map(|i| {
        let p = on(c, i as f32 / 8.0);
        let long = (p[0] - last[0]).hypot(p[1] - last[1]);
        last = p;
        long
    }).sum()
}

/// A short way along a stroke.
struct Step {
    from: P,
    to: P,
    way: P,
    /// The stroke's width in the middle.
    width: f32,
    length: f32,
    /// How many stamps are on it. This isn't a whole number.
    stamps: f32,
}

/// The quadratic curves of a stroke, with half the width at both ends, and what
/// `width` of the points is there. For a pencil stroke, that is an opacity.
fn curves(stroke: &Stroke, nib: [f64; 3]) -> Vec<(Curve, [f32; 2])> {
    let mut out = vec![];
    let half = |w: f64| (stroke.pencil.map_or(w, f64::from) / 2.0) as f32;
    let mut add = |q: [[f64; 2]; 3], w: [f64; 2]| {
        let p = q.map(|p| p.map(|n| n as f32));
        out.push(([p[0][0], p[0][1], p[1][0], p[1][1], p[2][0], p[2][1], half(w[0]), half(w[1])], w.map(|n| n as f32)));
    };
    if let [dot] = &stroke.points[..] {
        add([dot.path.position.map(f64::from); 3], [f64::from(dot.width); 2]);
    }
    for pair in stroke.points.windows(2) {
        let [a, b] = [pair[0].width, pair[1].width].map(f64::from);
        quadratics(&cubic(&pair[0].path, &pair[1].path), nib, |q, from, to| add(q, [from, to].map(|t| a + (b - a) * t)));
    }
    out
}

const ROUND: [f64; 3] = [1.0, 0.0, 1.0];

fn walk(stroke: &Stroke, full: f32, spacing: f32, mut f: impl FnMut(Step)) {
    for (c, _) in curves(stroke, ROUND) {
        let long = length(&c);
        let widest = c[6].max(c[7]).max(THIN * full);
        // Fine enough for the width to be right, and for stamps to be on the curve.
        let steps = (long / (widest * 0.25)).ceil().clamp(4.0, 256.0) as usize;
        let mut from = [c[0], c[1]];
        for i in 0..steps {
            let to = on(&c, (i + 1) as f32 / steps as f32);
            let t = (i as f32 + 0.5) / steps as f32;
            let (width, length) = (2.0 * (c[6] + (c[7] - c[6]) * t), (to[0] - from[0]).hypot(to[1] - from[1]));
            f(Step { from, to, way: way(&c, t), width, length, stamps: length / (spacing * width.max(THIN * full)) });
            from = to;
        }
    }
}

/// The shape of a stroke that has a brush. `None` if there is nothing to draw.
pub(crate) fn shape(stroke: &Stroke) -> Option<Shape> {
    let brush = &stroke.brush;
    let part = |name| number(brush, name) / 100.0;
    let (full, seed) = (full(stroke), find(brush, SEED).and_then(|v| v.as_int::<i32>().ok()).unwrap_or(0) as u32);
    let least = find(brush, LEAST).and_then(|v| v.as_float().ok()).unwrap_or(0.0).clamp(0.0, 0.99);
    let [s0, stamps0] = start(brush);
    let tip = choice(brush, "tip", &TIPS);
    let (roundness, turn) = (part("roundness"), number(brush, "angle").to_radians());
    let faintest = if stroke.pencil.is_some() { 1.0 } else { part("faintest") };
    // Where a stroke is narrower, the pen was pressed less.
    let press = |width: f32| ((width / full - least) / (1.0 - least)).clamp(0.0, 1.0);
    // How hard the pen was pressed, and how strong the stroke is.
    let touch = |width: f32| match stroke.pencil {
        Some(_) => (width.clamp(0.0, 1.0), width.clamp(0.0, 1.0)),
        None => (press(width), faintest + (1.0 - faintest) * press(width)),
    };

    let mut rows: Vec<Curve> = vec![];
    let mut more: Vec<Curve> = vec![];
    let mut nib = [1.0, 0.0, 1.0];
    let mut flat = [[0.0; 8], [f32::MIN, f32::MAX, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]];
    if tip == tips::LINE {
        let (sin, cos) = f64::from(turn).sin_cos();
        let thin = 1.0 / f64::from(roundness);
        let wide = [cos * cos + thin * sin * sin, sin * cos * (1.0 - thin), sin * sin + thin * cos * cos];
        nib = wide.map(|n| n as f32);
        let mut s = s0;
        for (c, w) in curves(stroke, wide) {
            let (from, long) = (s, length(&c) / full);
            s += long;
            let [(p0, o0), (p1, o1)] = w.map(touch);
            rows.push(c);
            more.push([from, s, o0, o1, p0, p1, 0.0, 0.0]);
        }
        let (first, last) = (rows.first()?, rows.last()?);
        let closed = (first[0] - last[4]).hypot(first[1] - last[5]) < 0.01 * full;
        if switch(brush, "flat") && !closed {
            let (d0, d1) = (way(first, 0.0), way(last, 1.0));
            flat[0] = [first[0], first[1], d0[0], d0[1], last[4], last[5], d1[0], d1[1]];
            // Only near the ends, since the line can come past here again.
            flat[1][..2].copy_from_slice(&[s0 + 0.75, s - 0.75]);
        }
    } else {
        let spacing = part("spacing");
        let count = number(brush, "count").round().max(1.0);
        let mut total = 0.0;
        walk(stroke, full, spacing, |step| total += step.stamps);
        let spread = (total * count / MOST).max(1.0);
        let (scatter, follow) = (part("scatter"), switch(brush, "follow"));
        let [vary_size, vary_angle, vary_flow] = ["sizeJitter", "angleJitter", "flowJitter"].map(part);
        let (flow, hue, light) = (part("flow"), part("hue"), part("light"));
        let mut stamp = |at: P, way: P, width: f32, index: u32| {
            for i in 0..count as u32 {
                // Up to 16 stamps in one place, with eight numbers each.
                let r = random(seed, index.wrapping_mul(128), i);
                let (a, b) = ([r[0], r[1], r[2], r[3]], [r[4], r[5], r[6]]);
                let half = width / 2.0 * (1.0 - vary_size * a[0]);
                if half < 1e-4 * full {
                    continue;
                }
                let (sin, cos) = (a[1] * TAU).sin_cos();
                let away = scatter * width * a[2].sqrt();
                let at = [at[0] + away * cos, at[1] + away * sin];
                let along = if follow { way[1].atan2(way[0]) } else { 0.0 };
                let (sin, cos) = (turn + along + vary_angle * (a[3] - 0.5) * TAU).sin_cos();
                let (p, o) = match stroke.pencil {
                    // The width of a pencil is the same everywhere.
                    Some(_) => (1.0, 1.0),
                    None => touch(width),
                };
                rows.push([at[0], at[1], at[0], at[1], at[0], at[1], half, half]);
                let flat = half * roundness;
                more.push([cos / half, sin / half, -sin / flat, cos / flat, flow * o * (1.0 - vary_flow * b[0]), p, hue * (b[1] - 0.5), light * (2.0 * b[2] - 1.0)]);
            }
        };
        if let [dot] = &stroke.points[..] {
            stamp(dot.path.position, [1.0, 0.0], stroke.width_at(dot), stamps0 as u32);
        } else {
            let mut n = stamps0 / spread;
            let mut next = n.ceil();
            walk(stroke, full, spacing, |step| {
                let end = n + step.stamps / spread;
                while next <= end && step.stamps > 0.0 {
                    let t = ((next - n) * spread / step.stamps).clamp(0.0, 1.0);
                    stamp([0, 1].map(|i| step.from[i] + (step.to[i] - step.from[i]) * t), step.way, step.width, next as u32);
                    next += 1.0;
                }
                n = end;
            });
        }
        if rows.is_empty() {
            return None;
        }
    }
    if stroke.pencil.is_some()
        && tip != tips::LINE
    {
        fade_stamps(stroke, &rows, &mut more);
    }

    let own = random(seed, u32::MAX, 0);
    let whole = tip == tips::LINE;
    let [hue, light] = if whole { [part("hue") * (own[0] - 0.5), part("light") * (2.0 * own[1] - 1.0)] } else { [0.0; 2] };
    let moved = if switch(brush, "grainMoves") { [own[2] * 512.0, own[3] * 512.0] } else { [0.0; 2] };
    let shape = tips::curves(tip);
    let bristles = if whole { number(brush, "bristles").round() } else { 0.0 };
    let bumps = 1.0 / (part("roughSize") * full);
    let on = |b: bool| f32::from(u8::from(b));
    let head: [Curve; HEAD] = [
        [nib[0], nib[1], nib[2], on(!whole), part("softness"), part("rough"), bumps, part("wet")],
        [choice(brush, "grain", &GRAINS) as f32, 1.0 / number(brush, "grainSize").max(0.01), part("grainDepth"), part("contrast"), moved[0], moved[1], bristles, part("gaps")],
        [part("dry"), hue, light, part("opacity"), on(switch(brush, "build")), shape.len() as f32, full, own[3] * 64.0],
        flat[0],
        flat[1],
    ];
    let extra = more.into_iter().chain(head).chain(shape.iter().copied()).collect();
    Shape::with(Kind::Brush, &stroke.color, 0.0, rows, extra)
}

/// Stamps of a pencil stroke get the opacity that the stroke has at the nearest
/// of its points.
fn fade_stamps(stroke: &Stroke, rows: &[Curve], more: &mut [Curve]) {
    let along = curves(stroke, ROUND);
    for (row, more) in rows.iter().zip(more) {
        let away = |c: &Curve, t: f32| {
            let p = on(c, t);
            (p[0] - row[0]).powi(2) + (p[1] - row[1]).powi(2)
        };
        let all = along.iter().flat_map(|(c, w)| (0..=4).map(move |i| (c, w, i as f32 / 4.0)));
        if let Some((_, w, t)) = all.min_by(|a, b| away(a.0, a.2).total_cmp(&away(b.0, b.2))) {
            let strong = (w[0] + (w[1] - w[0]) * t).clamp(0.0, 1.0);
            (more[4], more[5]) = (more[4] * strong, strong);
        }
    }
}

// From here on, the same as in `host.wgsl`.

fn hash(value: [u32; 2]) -> P {
    let mut h = value.map(|v| v.wrapping_mul(1664525).wrapping_add(1013904223));
    for _ in 0..2 {
        h[0] = h[0].wrapping_add(h[1].wrapping_mul(1664525));
        h[1] = h[1].wrapping_add(h[0].wrapping_mul(1664525));
        h = h.map(|n| n ^ (n >> 16));
    }
    h.map(|n| (n >> 8) as f32 / 16777216.0)
}
fn random_at(cell: P, seed: u32) -> P {
    let at = cell.map(|n| n.floor() as i32 as u32);
    hash([at[0].wrapping_add(seed.wrapping_mul(7919)), at[1].wrapping_add(seed.wrapping_mul(104729))])
}
fn noise_at(p: P, seed: u32) -> f32 {
    let corner = p.map(f32::floor);
    let t = [p[0] - corner[0], p[1] - corner[1]];
    let s = t.map(|t| t * t * t * (t * (t * 6.0 - 15.0) + 10.0));
    let lattice = |x: i32, y: i32| {
        let at = [corner[0] as i32 + x, corner[1] as i32 + y].map(|n| n as u32);
        let angle = TAU * hash([at[0].wrapping_add(seed.wrapping_mul(7919)), at[1]])[0];
        angle.cos() * (t[0] - x as f32) + angle.sin() * (t[1] - y as f32)
    };
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let n = mix(mix(lattice(0, 0), lattice(1, 0), s[0]), mix(lattice(0, 1), lattice(1, 1), s[0]), s[1]);
    (0.5 + FRAC_1_SQRT_2 * n).clamp(0.0, 1.0)
}
/// Noise that uses the whole range from 0 to 1.
fn bumps(p: P, seed: u32) -> f32 {
    ((noise_at(p, seed) - 0.5) * 1.7 + 0.5).clamp(0.0, 1.0)
}
fn smoothstep(a: f32, b: f32, n: f32) -> f32 {
    let t = ((n - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn fract(n: f32) -> f32 {
    n - n.floor()
}

/// How high the surface is at a place, from 0 to 1.
fn surface(kind: usize, q: P) -> f32 {
    let turned = [(q[0] + q[1]) * FRAC_1_SQRT_2, (q[1] - q[0]) * FRAC_1_SQRT_2];
    // The scales of two layers of noise, and how much the second one counts.
    let (coarse, fine, share) = match kind {
        1 => ([1.0; 2], [2.3; 2], 0.35),
        2 => ([1.0; 2], [0.8; 2], 0.4),
        3 => ([0.4; 2], [2.2; 2], 0.55),
        4 => {
            let r = random_at(q, 16);
            let away = (fract(q[0]) - 0.25 - 0.5 * r[0]).hypot(fract(q[1]) - 0.25 - 0.5 * r[1]);
            return (away * (1.3 + 3.0 * fract(16.0 * (r[0] + r[1])))).min(1.0);
        }
        5 => ([0.16, 1.6], [0.4, 4.0], 0.2),
        6 => return 0.5 + 0.25 * ((TAU * turned[0]).cos() + (TAU * turned[1]).cos()),
        7 => return 0.5 + 0.5 * (TAU * turned[0]).cos(),
        8 => return 0.5 + 0.5 * (TAU * turned[0]).cos().max((TAU * turned[1]).cos()),
        STREAKS => ([0.12, 1.0], [0.3, 2.7], 0.4),
        _ => ([1.0; 2], [0.5; 2], 1.0),
    };
    let mut a = bumps([q[0] * coarse[0], q[1] * coarse[1]], 11);
    let warp = if kind == MARBLE { a } else { 0.0 };
    let b = bumps([q[0] * fine[0] + warp, q[1] * fine[1]], 12);
    if kind == 2 {
        // Threads that go over and under each other.
        let over = fract((q[0].floor() + q[1].floor()) * 0.5) > 0.25;
        a = (PI * fract(if over { q[1] } else { q[0] })).sin();
    }
    let height = a + (b - a) * share;
    if kind == MARBLE { 1.0 - (2.0 * height - 1.0).abs() } else { height }
}
/// How much paint stays on a surface.
fn grain(height: f32, depth: f32, contrast: f32, press: f32) -> f32 {
    let soft = 0.02 + 0.4 * (1.0 - contrast);
    let lost = depth * (1.0 - 0.45 * press) * (1.0 + soft) - soft;
    smoothstep(lost - soft, lost + soft, height)
}
/// Whether there is a hair of the brush `across` the line, from 0 to 1.
fn bristle(head: [f32; 4], across: f32, along: f32, press: f32) -> f32 {
    let [count, gaps, dry, own] = head;
    let hair = (across * count).floor().clamp(0.0, count - 1.0);
    let r = random_at([hair, own], 23);
    // With small gaps, most hairs stick together.
    let mut wide = 1.0 - gaps * (r[0] * r[0] * (1.0 - gaps * gaps) + gaps * gaps);
    if dry > 0.0 {
        let paint = 0.6 * bumps([along * 0.35, hair * 7.31 + own], 24) + 0.4 * bumps([along * 1.3, hair * 3.17 + own], 25);
        let least = dry * (0.85 - 0.35 * press);
        wide *= smoothstep(least - 0.04, least + 0.12, paint);
    }
    f32::from(u8::from((fract(across * count) - 0.5).abs() <= 0.5 * wide))
}
/// Turns the hue by a part of a turn, and makes a color lighter or darker. The
/// color is multiplied by its alpha.
fn varied(color: [f32; 4], hue: f32, light: f32) -> [f32; 4] {
    let [r, g, b, a] = color;
    let mut c = [r, g, b];
    if hue != 0.0 {
        let (sin, cos) = (hue * TAU).sin_cos();
        let gray = (r + g + b) / 3.0 * (1.0 - cos);
        let k = 0.57735027 * sin;
        c = [r * cos + (b - g) * k + gray, g * cos + (r - b) * k + gray, b * cos + (g - r) * k + gray].map(|n| n.max(0.0));
    }
    c = c.map(|n| if light > 0.0 { n + (a - n) * light * light } else { n * (1.0 + light) });
    [c[0], c[1], c[2], a]
}

fn in_tip(tip: &[Curve], p: P) -> bool {
    let mut winding = 0;
    for c in tip {
        let [x0, y0, x1, y1, x2, y2] = [0, 1, 2, 3, 4, 5].map(|i| c[i] - p[i % 2]);
        let above = y0 > 0.0;
        if above == (y2 > 0.0) {
            continue;
        }
        let b = y0 - y1;
        let root = (b * b - (y0 - 2.0 * y1 + y2) * y0).max(0.0).sqrt();
        let divisor = b + if above { root } else { -root };
        let t = if divisor != 0.0 { (y0 / divisor).clamp(0.0, 1.0) } else { 0.0 };
        let x = (1.0 - t) * ((1.0 - t) * x0 + t * x1) + t * ((1.0 - t) * x1 + t * x2);
        if x > 0.0 {
            winding += if above { 1 } else { -1 };
        }
    }
    winding != 0
}

/// The color of a shape at a place, multiplied by its alpha. `color` is that of
/// the stroke, also multiplied. This is only for shapes from [`shape`].
pub fn color_at(shape: &Shape, color: [f32; 4], p: P) -> [f32; 4] {
    let count = shape.curves.len();
    let Some((more, rest)) = shape.extra.split_at_checked(count) else { return [0.0; 4] };
    let Some((head, tip)) = rest.split_at_checked(HEAD) else { return [0.0; 4] };
    let [h0, h1, h2, h3, h4] = [0, 1, 2, 3, 4].map(|i: usize| head[i]);
    let (soft, rough, freq, wet) = (h0[4], h0[5], h0[6], h0[7]);
    let kind = h1[0] as usize;
    let own = h2[7];
    let q = [p[0] * h1[1] + h1[4], p[1] * h1[1] + h1[5]];
    let high = if kind > 0 && (kind != STREAKS || h0[3] > 0.0) { surface(kind, q) } else { 1.0 };
    let bump = [p[0] * freq + own, p[1] * freq - own];
    let near = |c: &Curve| {
        let r = c[6].max(c[7]);
        (0..2).all(|i| p[i] >= c[i].min(c[i + 2]).min(c[i + 4]) - r && p[i] <= c[i].max(c[i + 2]).max(c[i + 4]) + r)
    };
    if h0[3] == 0.0 {
        let edge = if rough > 0.0 { 1.0 - 0.7 * rough * bumps(bump, 26) } else { 1.0 };
        let nib = |v: P| [h0[0] * v[0] + h0[1] * v[1], h0[1] * v[0] + h0[2] * v[1]];
        let directed = h1[6] > 0.0 || kind == STREAKS;
        let (mut strongest, mut inside) = (0.0f32, 1.0f32);
        // How far along and across the line it is there, and the pressure.
        let (mut nearest, mut thick) = ([0.0, 0.0, 1.0, 2.0], 1.0);
        for (c, m) in shape.curves.iter().zip(more).filter(|(c, _)| near(c)) {
            let a = nib([c[0] - p[0], c[1] - p[1]]);
            let b = nib([c[2] - c[0], c[3] - c[1]]);
            let k = nib([c[4] - 2.0 * c[2] + c[0], c[5] - 2.0 * c[3] + c[1]]);
            let grow = c[7] - c[6];
            let at = |t: f32| [0, 1].map(|i| a[i] + t * (2.0 * b[i] + t * k[i]));
            let long = |v: P| (v[0] * v[0] + v[1] * v[1]).sqrt();
            let (mut t, mut best) = (0.0, long(a) - c[6]);
            for s in 1..=4 {
                let u = s as f32 * 0.25;
                let gap = long(at(u)) - (c[6] + u * grow);
                if gap < best {
                    (best, t) = (gap, u);
                }
            }
            for _ in 0..5 {
                let q = at(t);
                let v = [0, 1].map(|i| 2.0 * (b[i] + t * k[i]));
                let speed = v[0] * v[0] + v[1] * v[1];
                let divisor = (speed + 2.0 * (q[0] * k[0] + q[1] * k[1]) - grow * grow).max(0.25 * speed);
                if divisor > 0.0 {
                    t = (t - (q[0] * v[0] + q[1] * v[1] - grow * long(q)) / divisor).clamp(0.0, 1.0);
                }
            }
            let q = at(t);
            let radius = c[6] + t * grow;
            if radius <= 0.0 || long(q) > radius * edge {
                continue;
            }
            let along = m[0] + (m[1] - m[0]) * t;
            let past = |x: f32, y: f32, dx: f32, dy: f32| (p[0] - x) * dx + (p[1] - y) * dy;
            if along < h4[0] && past(h3[0], h3[1], h3[2], h3[3]) < 0.0 || along > h4[1] && past(h3[4], h3[5], h3[6], h3[7]) > 0.0 {
                continue;
            }
            let away = long(q) / (radius * edge);
            let press = m[4] + (m[5] - m[4]) * t;
            inside = inside.min(away);
            let mut strong = m[2] + (m[3] - m[2]) * t;
            if soft > 0.0 {
                strong *= 1.0 - smoothstep(1.0 - soft, 1.0, away);
            }
            let v = [b[0] + t * k[0], b[1] + t * k[1]];
            let fast = long(v).max(1e-9);
            // Hairs and streaks go on straight at the ends.
            let across = (v[0] * q[1] - v[1] * q[0]) / fast;
            let along = along - (v[0] * q[0] + v[1] * q[1]) / fast / h2[6];
            // Those have to follow the nearest part of the line, or the ends of its
            // curves would show. Everything else is as strong as it gets.
            if directed {
                if away < nearest[3] {
                    (nearest, thick, strongest) = ([along, across, press, away], radius, strong);
                }
                continue;
            }
            if kind > 0 {
                strong *= grain(high, h1[2], h1[3], press);
            }
            strongest = strongest.max(strong);
        }
        if directed && strongest > 0.0 {
            let [along, across, press, _] = nearest;
            if h1[6] > 0.0 {
                strongest *= bristle([h1[6], h1[7], h2[0], own], 0.5 + 0.5 * across / thick, along, press);
            }
            let height = if kind == STREAKS { surface(kind, [along * h2[6] * h1[1], across * h1[1] + own]) } else { high };
            if kind > 0 {
                strongest *= grain(height, h1[2], h1[3], press);
            }
        }
        if wet > 0.0 {
            strongest *= 1.0 - 0.75 * wet * (1.0 - smoothstep(0.55, 1.0, inside));
        }
        return varied(color, h2[1], h2[2]).map(|n| n * strongest.min(1.0) * h2[3]);
    }
    let (mut sum, mut unit, mut most) = ([0.0f32; 4], [0.0f32; 4], 0.0f32);
    let push = if rough > 0.0 { [noise_at(bump, 26) - 0.5, noise_at([bump[0] + 31.7, bump[1]], 27) - 0.5] } else { [0.0; 2] };
    for (c, m) in shape.curves.iter().zip(more).filter(|(c, _)| near(c)) {
        let d = [p[0] - c[0], p[1] - c[1]];
        let grown = 1.0 + 0.5 * rough;
        let l = [(m[0] * d[0] + m[1] * d[1]) * grown + rough * push[0] * 1.6, (m[2] * d[0] + m[3] * d[1]) * grown + rough * push[1] * 1.6];
        let away = (l[0] * l[0] + l[1] * l[1]).sqrt();
        let mut strong = m[4];
        if tip.is_empty() {
            if away > 1.0 {
                continue;
            }
            if soft > 0.0 {
                strong *= 1.0 - smoothstep(1.0 - soft, 1.0, away);
            }
            if wet > 0.0 {
                strong *= 1.0 - 0.75 * wet * (1.0 - smoothstep(0.55, 1.0, away));
            }
        } else if !in_tip(tip, l) {
            continue;
        }
        if kind > 0 {
            strong *= grain(high, h1[2], h1[3], m[5]);
        }
        let own = varied(color, m[6], m[7]);
        if h2[4] > 0.0 {
            sum = [0, 1, 2, 3].map(|i| own[i] * strong + (1.0 - own[3] * strong) * sum[i]);
        } else {
            // The later one covers the earlier, but it doesn't get any stronger.
            unit = [0, 1, 2, 3].map(|i| if most > 0.0 { unit[i] + (own[i] - unit[i]) * strong } else { own[i] });
            most = most.max(strong);
        }
    }
    let all = if h2[4] > 0.0 { sum } else { unit.map(|n| n * most) };
    all.map(|n| n * h2[3])
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Color, Id, PathPoint};

    fn line(brush: Object) -> Stroke {
        let point = |x: f32, width| StrokePoint { path: PathPoint { position: [x, 0.0], handle_in: [-100.0, 0.0], handle_out: [100.0, 0.0] }, width };
        let color = Color::Fixed { space: "linear-srgb".into(), rgba: [0.0, 0.0, 0.0, 1.0] };
        Stroke { id: Id::new("s"), color, points: vec![point(0.0, 10.0), point(300.0, 20.0)], pencil: None, brush, extra: vec![] }
    }
    fn brush(values: &[(&str, Value)]) -> Object {
        save(&values.iter().map(|(name, v)| (name.to_string(), v.clone())).collect(), 20.0, 0.1, 1.0, 9)
    }
    fn stamps() -> Object {
        brush(&[("tip", Value::text("Leaf")), ("spacing", Value::float(80.0)), ("scatter", Value::float(50.0)), ("sizeJitter", Value::float(50.0)), ("angleJitter", Value::float(50.0))])
    }

    #[test]
    fn stamps_are_as_far_apart_as_the_line_is_wide() {
        let even = brush(&[("tip", Value::text("Star")), ("spacing", Value::float(100.0))]);
        let shape = shape(&line(even)).unwrap();
        let x: Vec<f32> = shape.curves.iter().map(|c| c[0]).collect();
        let gaps: Vec<f32> = x.windows(2).map(|x| x[1] - x[0]).collect();
        assert!(x[0] == 0.0 && gaps.is_sorted() && (gaps[0] - 10.2).abs() < 0.3 && (gaps[gaps.len() - 1] - 19.5).abs() < 0.6, "{gaps:?}");
        assert!((shape.curves[0][6] - 5.0).abs() < 0.1, "half as large as the line is wide");
    }

    #[test]
    fn what_is_left_of_a_stroke_keeps_its_stamps_where_they_were() {
        let whole = line(stamps());
        let cut = |stroke: &Stroke, from: f32| {
            // The part of the straight line from `from` on, and the one before.
            let width = |x: f32| 10.0 + 10.0 * x / 300.0;
            let point = |x: f32, third: f32| StrokePoint { path: PathPoint { position: [x, 0.0], handle_in: [-third, 0.0], handle_out: [third, 0.0] }, width: width(x) };
            let start = stroke.points[0].path.position[0];
            let gone = [point(start, (from - start) / 3.0), point(from, (from - start) / 3.0)];
            Stroke { points: vec![point(from, (300.0 - from) / 3.0), point(300.0, (300.0 - from) / 3.0)], brush: after(stroke, &gone), ..stroke.clone() }
        };
        let once = cut(&whole, 120.0);
        // Cutting twice is the same as cutting once.
        let twice = cut(&cut(&whole, 50.0), 120.0);
        let all = shape(&whole).unwrap();
        for part in [once, twice] {
            let part = shape(&part).unwrap();
            assert!((8..all.curves.len()).contains(&part.curves.len()));
            let skipped = all.curves.len() - part.curves.len();
            for (i, c) in part.curves.iter().enumerate() {
                let before = all.curves[skipped + i];
                assert!((0..8).all(|k| (c[k] - before[k]).abs() < 0.2), "stamp {i}: {c:?} {before:?}");
            }
        }
    }

    #[test]
    fn settings_survive_on_a_stroke_and_strange_ones_do_no_harm() {
        let values: Object = [("tip", Value::text("Leaf")), ("grain", Value::text("Chalk")), ("grainSize", Value::float(5.0)), ("scatter", Value::float(40.0))].map(|(k, v)| (k.to_string(), v)).to_vec();
        // The drawing is shown at half its size.
        let stroke = line(save(&values, 20.0, 0.25, 2.0, 1));
        assert_eq!(number(&stroke.brush, "grainSize"), 10.0);
        let back = load(&stroke, 2.0);
        for (name, value) in values.iter().chain(&vec![("size".into(), Value::float(10.0)), ("lightest".into(), Value::float(25.0))]) {
            assert_eq!(find(&back, name), Some(value), "{name}");
        }
        let odd = [
            vec![("tip".to_string(), Value::text("Of another version"))],
            vec![("tip".into(), Value::text("Dot")), ("spacing".into(), Value::float(-4.0)), ("count".into(), Value::float(1e9)), ("full".into(), Value::float(-1.0))],
            vec![("grain".into(), Value::Bool(true)), ("grainSize".into(), Value::float(0.0)), ("least".into(), Value::float(7.0)), ("seed".into(), Value::text("x")), ("start".into(), Value::Array(vec![]))],
            vec![("roundness".into(), Value::Null), ("roughSize".into(), Value::float(0.0)), ("bristles".into(), Value::float(-3.0))],
        ];
        for brush in odd {
            let mut stroke = line(brush);
            let shape = super::shape(&stroke).unwrap();
            assert!(shape.curves.len() <= 17 * MOST as usize && color_at(&shape, [0.0, 0.0, 0.0, 1.0], [150.0, 1.0]).iter().all(|n| n.is_finite()));
            // Without any width, there may be nothing to draw.
            stroke.points.iter_mut().for_each(|p| p.width = 0.0);
            super::shape(&stroke);
            stroke.points.clear();
            assert!(super::shape(&stroke).is_none());
        }
    }
}
