use super::{numbers, saved};
use studio_api::{Description, Interact};
use studio_api::icons;
use studio_api::{
    Action, Area, Changes, Drag, Eval, GpuType, GpuValue, Handle, Line, Look, MapResult, NodeType, Overlay, Pointer, Role, Style, Tool,
};
use std::sync::Arc;

/// Bends its input along a curve. The user first draws a curve along the part to
/// bend. Moving that curve then takes everything beside it along: a point keeps
/// its place along the curve and its distance from it.
///
/// The curve as it was drawn is saved as `curve`. The numbers `x0`, `y0`, `hx0`,
/// `hy0` and so on say how far each point and its handle have moved since, so
/// they can be animated.
pub struct CurveDeform;

const DRAW: &str = "draw";
const SETUP: &str = "setup";

/// A point of the curve: a position, and the way to its handle. The handle on
/// the other side is its mirror image.
type Knot = [f32; 4];
type P = [f32; 2];

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn scale(a: P, n: f32) -> P {
    [a[0] * n, a[1] * n]
}
fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: P, b: P) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}
fn length(a: P) -> f32 {
    a[0].hypot(a[1])
}

/// The curve as it was drawn.
fn rest(eval: &Eval) -> Vec<Knot> {
    numbers(eval.value("curve")).as_chunks().0.to_vec()
}
fn names(i: usize) -> [String; 4] {
    ["x", "y", "hx", "hy"].map(|n| format!("{n}{i}"))
}
/// The curve as it is on this frame.
fn posed(eval: &Eval, rest: &[Knot]) -> Vec<Knot> {
    let moved = |(i, knot): (usize, &Knot)| {
        let names = names(i);
        std::array::from_fn(|k| knot[k] + eval.number(&names[k], 0.0))
    };
    rest.iter().enumerate().map(moved).collect()
}

/// A smooth curve through points.
fn smooth(points: &[P]) -> Vec<Knot> {
    let at = |i: usize| points[i.min(points.len() - 1)];
    let knot = |i: usize| {
        let along = sub(at(i + 1), at(i.saturating_sub(1)));
        // A third of the way to the neighbors, which the ends have one of.
        let share = if i == 0 || i + 1 == points.len() { 3.0 } else { 6.0 };
        [points[i][0], points[i][1], along[0] / share, along[1] / share]
    };
    (0..points.len()).map(knot).collect()
}

/// Points along a curve, with the direction at each one.
fn trace(knots: &[Knot]) -> Vec<(P, P)> {
    let segments = knots.len().saturating_sub(1).max(1);
    let steps = (64 / segments).clamp(4, 16);
    let mut out = vec![];
    for pair in knots.windows(2) {
        let (a, d) = ([pair[0][0], pair[0][1]], [pair[1][0], pair[1][1]]);
        let (b, c) = (add(a, [pair[0][2], pair[0][3]]), sub(d, [pair[1][2], pair[1][3]]));
        for i in 0..=steps {
            if i == 0 && !out.is_empty() {
                continue;
            }
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let at = add(add(scale(a, u * u * u), scale(b, 3.0 * u * u * t)), add(scale(c, 3.0 * u * t * t), scale(d, t * t * t)));
            let along = add(add(scale(sub(b, a), u * u), scale(sub(c, b), 2.0 * u * t)), scale(sub(d, c), t * t));
            // Without handles, the ends have no direction of their own.
            let along = if length(along) > 1e-4 { along } else { sub(d, a) };
            let n = length(along);
            out.push((at, if n > 0.0 { scale(along, 1.0 / n) } else { [1.0, 0.0] }));
        }
    }
    out
}

/// For each point along the curve: where it is now and the direction beside it,
/// then the same for the curve as it was drawn.
fn table(posed: &[Knot], rest: &[Knot]) -> Vec<f32> {
    let side = |d: P| [-d[1], d[0]];
    let row = |((p, d), (q, e)): ((P, P), (P, P))| [p, side(d), q, side(e)].concat();
    trace(posed).into_iter().zip(trace(rest)).flat_map(row).collect()
}

/// Where a point beside one curve is beside the other. This does the same as the
/// shader. With `back`, it goes the other way.
fn bend(table: &[f32], p: P, back: bool) -> P {
    let shift = if back { 4 } else { 0 };
    let read = |i: usize, k: usize| {
        let at = i * 8 + (k + shift) % 8;
        [table[at], table[at + 1]]
    };
    let count = table.len() / 8;
    let mut best = (f32::INFINITY, p);
    let mut offer = |distance: f32, to: P| {
        if distance < best.0 {
            best = (distance, to);
        }
    };
    for i in 0..count - 1 {
        let (a, n, q, m) = (sub(p, read(i, 0)), read(i, 2), read(i, 4), read(i, 6));
        let (da, dn) = (sub(read(i + 1, 0), read(i, 0)), sub(read(i + 1, 2), n));
        let (dq, dm) = (sub(read(i + 1, 4), q), sub(read(i + 1, 6), m));
        for s in roots(cross(a, n), cross(a, dn) - cross(da, n), -cross(da, dn)) {
            if (-1e-4..=1.0001).contains(&s) {
                let (away, side) = (sub(a, scale(da, s)), add(n, scale(dn, s)));
                let d = dot(away, side) / dot(side, side).max(1e-9);
                offer(length(away), add(add(q, scale(dq, s)), scale(add(m, scale(dm, s)), d)));
            }
        }
    }
    // Beyond the ends, the curve goes on in a straight line.
    for (i, way) in [(0, -1.0), (count - 1, 1.0)] {
        let (a, n, q, m) = (sub(p, read(i, 0)), read(i, 2), read(i, 4), read(i, 6));
        let along = dot(a, [n[1], -n[0]]);
        if along * way >= 0.0 {
            offer(length(a), add(add(q, scale([m[1], -m[0]], along)), scale(m, dot(a, n))));
        }
    }
    best.1
}

/// Where c0 + c1 s + c2 s² is zero.
fn roots(c0: f32, c1: f32, c2: f32) -> [f32; 2] {
    let square = c1 * c1 - 4.0 * c0 * c2;
    if square < 0.0 {
        return [f32::NAN; 2];
    }
    let q = -0.5 * (c1 + square.sqrt().copysign(c1));
    [c0 / q, q / c2]
}

impl CurveDeform {
    fn draft(&self, eval: &Eval) -> Vec<P> {
        numbers(eval.value("draft")).as_chunks().0.to_vec()
    }
}

fn curve_line(knots: &[Knot], style: Style) -> Line {
    Line { points: trace(knots).into_iter().map(|p| p.0).collect(), style }
}

impl NodeType for CurveDeform {
    fn describe(&self) -> Description {
        Description {
            label: "Curve deform".into(),
            group: "Deform".into(),
            about: "Bends a drawing along a curve that you draw".into(),
            tools: const { &[
                Tool::new(DRAW, "Draw curve", "Click along the middle of the part to bend. Double-click or press Enter to finish, Esc to cancel", icons::CURVE),
                Tool::new(SETUP, "Adjust curve", "This is the drawing without bending. Drag the curve to fit it. Esc or the button again goes back to animating", icons::ADJUST),
            ] }.into(),
            params: vec![("curve", GpuType::Numbers)].into(),
            kernel: "
fn cross2(a: vec2f, b: vec2f) -> f32 { return a.x * b.y - a.y * b.x; }

// See `bend` in curve.rs, which does the same.
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    let rows = params.curve.count / 8u;
    if (rows < 2u) { return input_image(p, ctx); }
    var best = 1e30;
    var to = p;
    var at = point_at(params.curve, 0u);
    var n = point_at(params.curve, 1u);
    var q = point_at(params.curve, 2u);
    var m = point_at(params.curve, 3u);
    let first = p - at;
    let before = dot(first, vec2f(n.y, -n.x));
    if (before <= 0.0) {
        best = length(first);
        to = q + vec2f(m.y, -m.x) * before + m * dot(first, n);
    }
    for (var i = 1u; i < rows; i++) {
        let at2 = point_at(params.curve, 4u * i);
        let start = at;
        at = at2;
        // Most parts are too far away to matter.
        if (distance(p, (start + at2) * 0.5) - distance(start, at2) * 0.501 >= best) { continue; }
        let n = point_at(params.curve, 4u * i - 3u);
        let q = point_at(params.curve, 4u * i - 2u);
        let m = point_at(params.curve, 4u * i - 1u);
        let n2 = point_at(params.curve, 4u * i + 1u);
        let q2 = point_at(params.curve, 4u * i + 2u);
        let m2 = point_at(params.curve, 4u * i + 3u);
        let a = p - start;
        let da = at2 - start;
        let dn = n2 - n;
        let c0 = cross2(a, n);
        let c1 = cross2(a, dn) - cross2(da, n);
        let c2 = -cross2(da, dn);
        let square = c1 * c1 - 4.0 * c0 * c2;
        if (square >= 0.0) {
            let k = -0.5 * (c1 + select(sqrt(square), -sqrt(square), c1 < 0.0));
            for (var j = 0u; j < 2u; j++) {
                let top = select(k, c0, j == 0u);
                let under = select(c2, k, j == 0u);
                if (under == 0.0) { continue; }
                let s = top / under;
                if (s < -1e-4 || s > 1.0001) { continue; }
                let away = a - s * da;
                let distance = length(away);
                if (distance < best) {
                    let side = n + s * dn;
                    best = distance;
                    to = mix(q, q2, s) + mix(m, m2, s) * dot(away, side) / max(dot(side, side), 1e-9);
                }
            }
        }
    }
    n = point_at(params.curve, 4u * rows - 3u);
    q = point_at(params.curve, 4u * rows - 2u);
    m = point_at(params.curve, 4u * rows - 1u);
    let last = p - at;
    let after = dot(last, vec2f(n.y, -n.x));
    if (after >= 0.0 && length(last) < best) {
        to = q + vec2f(m.y, -m.x) * after + m * dot(last, n);
    }
    return input_image(to, ctx);
}".into(),
            ..Description::new("core.curve", Role::PerLayer)
        }
    }
    fn more_numbers(&self, eval: &Eval) -> Vec<(String, f32)> {
        (0..rest(eval).len()).flat_map(names).map(|name| (name, 0.0)).collect()
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let rest = rest(eval);
        let now = posed(eval, &rest);
        // While the curve is being set up, the drawing shows as it is.
        let still = rest.len() < 2 || eval.tool.is_some() || now == rest;
        vec![GpuValue::Numbers(if still { Arc::new([]) } else { table(&now, &rest).into() })]
    }
    fn area(&self, values: &[GpuValue], input: Area) -> Area {
        let Some(table) = curve(values) else { return input };
        if input.is_empty() {
            return input;
        }
        let corners = [input.min, input.max, [input.min[0], input.max[1]], [input.max[0], input.min[1]]];
        let mut area = Area::EMPTY;
        let mut cover = |at: P| area = area.union(Area { min: at, max: at });
        // How far the input reaches from a place on the drawn curve, in a direction.
        let reach = |q: P, way: P| corners.map(|c| dot(sub(c, q), way));
        let range = |all: &[f32]| (all.iter().copied().fold(0.0, f32::min), all.iter().copied().fold(0.0, f32::max));
        let rows: Vec<[P; 4]> = table.as_chunks::<8>().0.iter().map(|r| [0, 2, 4, 6].map(|k| [r[k], r[k + 1]])).collect();
        for pair in rows.windows(2) {
            let ([p, n, q, m], [p2, n2, q2, m2]) = (pair[0], pair[1]);
            // `bend` divides the distance to the side by the square of the
            // blended direction. In between, both stay within these.
            let (a, b, c, d) = (reach(q, m), reach(q, m2), reach(q2, m), reach(q2, m2));
            let middle = std::array::from_fn(|i| (b[i] + c[i]) / 2.0);
            let (left, right) = range(&[a, middle, d].concat());
            let least = (1.0 + dot(m, m2)) / 2.0;
            if least < 1e-3 {
                return Area::EVERYWHERE;
            }
            for side in [left / least, right / least] {
                cover(add(p, scale(n, side)));
                cover(add(p2, scale(n2, side)));
            }
        }
        for ([p, n, q, m], way) in [(rows[0], -1.0), (rows[rows.len() - 1], 1.0)] {
            let (left, right) = range(&reach(q, m));
            let after = range(&reach(q, scale([m[1], -m[0]], way))).1;
            for side in [left, right] {
                cover(add(add(p, scale(n, side)), scale([n[1], -n[0]], way * after)));
            }
        }
        area.grown(1.0)
    }
    fn to_input(&self, values: &[GpuValue], point: P) -> MapResult {
        MapResult::Point(curve(values).map_or(point, |t| bend(t, point, false)))
    }
    fn to_output(&self, values: &[GpuValue], point: P) -> MapResult {
        let Some(table) = curve(values) else { return MapResult::Point(point) };
        let out = bend(table, point, true);
        // Where the picture folds, some of the drawing doesn't show.
        let back = bend(table, out, false);
        if length(sub(back, point)) < 1.0 { MapResult::Point(out) } else { MapResult::Outside }
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for CurveDeform {
    fn first_tool(&self, eval: &Eval) -> Option<&'static str> {
        (rest(eval).len() < 2).then_some(DRAW)
    }
    fn pointer(&self, eval: &Eval, pointer: &Pointer) -> Changes {
        if eval.tool != Some(DRAW) {
            return if pointer.action == Action::Cancel { Changes::none().switch_to(None) } else { Changes::none() };
        }
        let mut draft = self.draft(eval);
        match pointer.action {
            Action::Press => {
                draft.push(pointer.at);
                Changes::none().save("draft", saved(draft.into_iter().flatten()))
            }
            Action::DoublePress | Action::Accept if draft.len() >= 2 => {
                // The old curve's animation doesn't fit the new one.
                let old = self.more_numbers(eval).into_iter().map(|n| n.0);
                let curve = smooth(&draft).into_iter().flatten();
                Changes::none().save("curve", saved(curve)).remove("draft").reset(old).switch_to(None)
            }
            Action::Cancel => Changes::none().remove("draft").switch_to(None),
            _ => Changes::none(),
        }
    }
    fn overlay(&self, eval: &Eval) -> Overlay {
        let point = |id, at, label: &'static str| Handle::new(id, at, Look::Point, label);
        if eval.tool == Some(DRAW) {
            let draft = self.draft(eval);
            let mut line = draft.clone();
            line.extend(eval.pointer.filter(|p| draft.last().is_some_and(|l| length(sub(*p, *l)) > eval.unit)));
            let handles = draft.iter().enumerate().map(|(i, p)| point(i * 3, *p, "")).collect();
            let lines = if line.len() > 1 { vec![curve_line(&smooth(&line), Style::Main)] } else { vec![] };
            return Overlay { lines, handles };
        }
        let rest = rest(eval);
        if rest.len() < 2 {
            return Overlay::default();
        }
        let setup = eval.tool == Some(SETUP);
        let now = if setup { rest.clone() } else { posed(eval, &rest) };
        let mut lines = vec![curve_line(&now, Style::Main)];
        if !setup && now != rest {
            lines.insert(0, curve_line(&rest, Style::Dashed));
        }
        let mut handles = vec![];
        for (i, k) in now.iter().enumerate() {
            let (at, way) = ([k[0], k[1]], [k[2], k[3]]);
            let direction = |id, to| Handle { from: Some(at), ..Handle::new(id, to, Look::Direction, "Change the direction") };
            if i + 1 < now.len() {
                handles.push(direction(i * 3 + 1, add(at, way)));
            }
            if i > 0 {
                handles.push(direction(i * 3 + 2, sub(at, way)));
            }
            handles.push(point(i * 3, at, if setup { "Move this point of the curve" } else { "Bend" }));
        }
        Overlay { lines, handles }
    }
    fn drag(&self, eval: &Eval, drag: &Drag) -> Changes {
        let (i, part) = (drag.handle / 3, drag.handle % 3);
        if eval.tool == Some(DRAW) {
            let mut draft = self.draft(eval);
            let Some(point) = draft.get_mut(i) else { return Changes::none() };
            *point = drag.to;
            return Changes::none().save("draft", saved(draft.into_iter().flatten()));
        }
        let mut rest = rest(eval);
        let setup = eval.tool == Some(SETUP);
        let now = if setup { rest.clone() } else { posed(eval, &rest) };
        let Some(knot) = now.get(i) else { return Changes::none() };
        let at = [knot[0], knot[1]];
        let mut new = *knot;
        match part {
            0 => [new[0], new[1]] = drag.to,
            1 => [new[2], new[3]] = sub(drag.to, at),
            _ => [new[2], new[3]] = sub(at, drag.to),
        }
        if setup {
            rest[i] = new;
            return Changes::none().save("curve", saved(rest.into_iter().flatten()));
        }
        let range = if part == 0 { 0..2 } else { 2..4 };
        let names = names(i);
        Changes::numbers(range.map(|k| (names[k].clone(), new[k] - rest[i][k])))
    }
}

/// The table, unless nothing is bent.
fn curve(values: &[GpuValue]) -> Option<&[f32]> {
    match values {
        [GpuValue::Numbers(table)] if table.len() >= 16 => Some(table),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_takes_what_is_beside_it_along() {
        // A straight line to the right, bent to go down.
        let rest = [[0.0, 0.0, 30.0, 0.0], [100.0, 0.0, 30.0, 0.0]];
        let now = [[0.0, 0.0, 0.0, 30.0], [0.0, 100.0, 0.0, 30.0]];
        let t = table(&now, &rest);
        let near = |a: P, b: P| length(sub(a, b)) < 0.01;
        // Halfway along and 10 below becomes halfway down and 10 to the left.
        assert!(near(bend(&t, [50.0, 10.0], true), [-10.0, 50.0]));
        assert!(near(bend(&t, [-10.0, 50.0], false), [50.0, 10.0]));
        // Beyond both ends.
        assert!(near(bend(&t, [-20.0, 5.0], true), [-5.0, -20.0]));
        assert!(near(bend(&t, [130.0, -5.0], true), [5.0, 130.0]));
    }

    #[test]
    fn bending_is_smooth_and_can_be_undone() {
        let rest = smooth(&[[0.0, 0.0], [100.0, 0.0], [200.0, 0.0]]);
        let now = smooth(&[[0.0, 0.0], [90.0, 30.0], [140.0, 110.0]]);
        let t = table(&now, &rest);
        let mut last: Option<P> = None;
        for i in 0..=1200 {
            let q = [i as f32 * 0.2 - 20.0, 20.0];
            let p = bend(&t, q, true);
            assert!(length(sub(bend(&t, p, false), q)) < 0.05, "{q:?} {p:?}");
            if let Some(last) = last {
                assert!(length(sub(p, last)) < 0.5, "a jump at {q:?}");
            }
            last = Some(p);
        }
    }
}
