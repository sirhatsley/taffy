//! Showing strokes as if they were being drawn.

use studio_api::{Description};
use studio_api::node::{Data, Eval, GpuType, GpuValue, NodeType, Role, Setting, Socket, ValueType};
use studio_api::shape::{Shape, ShapeSet};
use studio_api::{Area, MapResult};
use std::sync::Arc;
use studio_model::commands::STROKES;
use studio_model::{PathPoint, Stroke, StrokePoint};

/// Shows the strokes of a drawing up to some part of their length. The curves
/// themselves are cut, so they stay as sharp as any other.
pub struct DrawOn;

const ORDER: [&str; 2] = ["One after the other", "All at once"];

type P = [f32; 2];

/// One piece of a stroke between two of its points.
#[derive(Clone, Copy)]
struct Piece {
    curve: [P; 4],
    widths: [f32; 2],
}

/// How finely lengths are measured.
const STEPS: usize = 24;

fn mix(a: P, b: P, t: f32) -> P {
    [0, 1].map(|k| a[k] + (b[k] - a[k]) * t)
}
fn at(c: &[P; 4], t: f32) -> P {
    let (a, b, d) = (mix(c[0], c[1], t), mix(c[1], c[2], t), mix(c[2], c[3], t));
    mix(mix(a, b, t), mix(b, d, t), t)
}

impl Piece {
    /// The length up to each step.
    fn lengths(&self) -> [f32; STEPS + 1] {
        let mut out = [0.0; STEPS + 1];
        let mut last = self.curve[0];
        for i in 1..=STEPS {
            let next = at(&self.curve, i as f32 / STEPS as f32);
            out[i] = out[i - 1] + (next[0] - last[0]).hypot(next[1] - last[1]);
            last = next;
        }
        out
    }
    /// The part between two parameters.
    fn part(&self, from: f32, to: f32) -> Piece {
        let c = &self.curve;
        let corner = |a: f32, b: f32, d: f32| {
            let (x, y, z) = (mix(c[0], c[1], a), mix(c[1], c[2], a), mix(c[2], c[3], a));
            mix(mix(x, y, b), mix(y, z, b), d)
        };
        let width = |t: f32| self.widths[0] + (self.widths[1] - self.widths[0]) * t;
        Piece { curve: [corner(from, from, from), corner(from, from, to), corner(from, to, to), corner(to, to, to)], widths: [width(from), width(to)] }
    }
}

/// The parameter where a piece has some length.
fn place(lengths: &[f32; STEPS + 1], length: f32) -> f32 {
    let i = lengths.partition_point(|l| *l < length).clamp(1, STEPS);
    let span = lengths[i] - lengths[i - 1];
    let part = if span > 0.0 { ((length - lengths[i - 1]) / span).clamp(0.0, 1.0) } else { 1.0 };
    (i as f32 - 1.0 + part) / STEPS as f32
}

fn pieces(stroke: &Stroke) -> Vec<Piece> {
    let one = |pair: &[StrokePoint]| {
        let (a, b) = (&pair[0], &pair[1]);
        let add = |p: P, d: P| [p[0] + d[0], p[1] + d[1]];
        let (from, to) = (a.path.position, b.path.position);
        Piece { curve: [from, add(from, a.path.handle_out), add(to, b.path.handle_in), to], widths: [a.width, b.width] }
    };
    stroke.points.windows(2).map(one).collect()
}

/// A dot takes as long as a line that is as long as it is wide.
fn length(stroke: &Stroke) -> f32 {
    let length: f32 = pieces(stroke).iter().map(|p| p.lengths()[STEPS]).sum();
    if length > 0.0 { length } else { stroke.points.first().map_or(0.0, |p| stroke.width_at(p)) }
}

/// Cuts a stroke to what is between two lengths. It gets thinner towards `tip`,
/// over the length `taper`.
fn cut(stroke: &Stroke, from: f32, to: f32, tip: f32, taper: f32) -> Option<Stroke> {
    let whole = length(stroke);
    if to <= from || to <= 0.0 || from >= whole {
        return None;
    }
    let all = pieces(stroke);
    if all.iter().all(|p| p.lengths()[STEPS] == 0.0) {
        // It is there from its middle on.
        return (from <= whole / 2.0 && to >= whole / 2.0).then(|| stroke.clone());
    }
    let mut points: Vec<StrokePoint> = vec![];
    let mut start = 0.0;
    for piece in all {
        let lengths = piece.lengths();
        let end = start + lengths[STEPS];
        let (a, b) = (from.max(start), to.min(end));
        if b > a {
            // Where it gets thinner, short parts follow the width better.
            let near = taper > 0.0 && a.max(b - 1e-3) > tip - taper && a < tip + taper;
            let mut cuts = vec![a, b];
            if near {
                cuts.extend([tip - taper, tip + taper, tip].into_iter().filter(|n| *n > a && *n < b));
                cuts.sort_by(f32::total_cmp);
            }
            for pair in cuts.windows(2) {
                let [t0, t1] = [pair[0], pair[1]].map(|l| place(&lengths, l - start));
                let part = piece.part(t0, t1);
                let thin = |l: f32| if taper > 0.0 { ((tip - l).abs() / taper).min(1.0) } else { 1.0 };
                let [w0, w1] = [part.widths[0] * thin(pair[0]), part.widths[1] * thin(pair[1])];
                let c = part.curve;
                let away = |p: P, from: P| [p[0] - from[0], p[1] - from[1]];
                match points.last_mut() {
                    Some(last) => last.path.handle_out = away(c[1], c[0]),
                    None => points.push(StrokePoint { path: PathPoint { position: c[0], handle_out: away(c[1], c[0]), ..Default::default() }, width: w0 }),
                }
                points.push(StrokePoint { path: PathPoint { position: c[3], handle_in: away(c[2], c[3]), ..Default::default() }, width: w1 });
            }
        }
        start = end;
    }
    if points.len() < 2 {
        return None;
    }
    // What a brush leaves along the line stays in its place while the line grows.
    let gone = if from > 0.0 && !stroke.brush.is_empty() { cut(stroke, 0.0, from, 0.0, 0.0) } else { None };
    let brush = gone.map_or_else(|| stroke.brush.clone(), |gone| studio_api::ink::after(stroke, &gone.points));
    Some(Stroke { points, brush, ..stroke.clone() })
}

/// The part of all strokes between `start` and `end`, which go from 0 to 1.
fn drawn(strokes: &[Stroke], start: f32, end: f32, together: bool, reverse: bool, taper: f32) -> Vec<Stroke> {
    if start <= 0.0 && end >= 1.0 {
        return strokes.to_vec();
    }
    let lengths: Vec<f32> = strokes.iter().map(length).collect();
    let total: f32 = lengths.iter().sum();
    let mut before = 0.0;
    let mut out = vec![];
    for (stroke, own) in strokes.iter().zip(lengths) {
        // Everything is counted from the first point of this stroke.
        let (whole, offset) = if together { (own, 0.0) } else { (total, before) };
        let (from, to) = if reverse { (1.0 - end, 1.0 - start) } else { (start, end) };
        let (from, to) = (from * whole - offset, to * whole - offset);
        let tip = if reverse { from } else { to };
        // The tip gets its full width back just before the end.
        let left = (1.0 - end) * whole;
        out.extend(cut(stroke, from, to, tip, taper.min(left).min(to - from)));
        before += own;
    }
    out
}

impl NodeType for DrawOn {
    fn describe(&self) -> Description {
        Description {
            label: "Draw On".into(),
            group: "Drawing".into(),
            about: "Shows lines as if they were being drawn".into(),
            in_drawing: true,
            shows_strokes: true,
            inputs: const { &[Socket::new(STROKES, "Strokes", ValueType::Shapes)] }.into(),
            settings: const {
                &[
                    Setting::slider("end", "End", 100.0, 0.0, 100.0).hint("How much is drawn. Animate it from 0 to 100 to draw everything"),
                    Setting::slider("start", "Start", 0.0, 0.0, 100.0).hint("Where the lines start. Animate it to take them away from their beginning"),
                    Setting::choice("order", "Order", &ORDER),
                    Setting::switch("reverse", "Reverse", false).hint("Starts at the end of the last stroke"),
                    Setting::slider("taper", "Taper", 0.0, 0.0, 300.0).hint("Over which length the tip gets thinner"),
                ]
            }.into(),
            params: vec![("shapes", GpuType::Shapes)].into(),
            kernel: "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return strokes_color(params.shapes, p, ctx); }".into(),
            ..Description::new("core.drawOn", Role::Source)
        }
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        // Without a wire there is nothing to show, since the Brush node does.
        let Some(Data::Shapes(strokes)) = eval.input(STROKES) else { return vec![GpuValue::Shapes(Arc::default())] };
        let part = |name, default| (eval.number(name, default) / 100.0).clamp(0.0, 1.0);
        let strokes = drawn(&strokes, part("start", 0.0), part("end", 100.0), eval.choice("order", &ORDER) == 1, eval.switch("reverse", false), eval.number("taper", 0.0).max(0.0));
        vec![GpuValue::Shapes(Arc::new(ShapeSet::new(strokes.iter().filter_map(Shape::line).collect())))]
    }
    fn area(&self, values: &[GpuValue], _input: Area) -> Area {
        match values {
            [GpuValue::Shapes(shapes)] => shapes.area(),
            _ => Area::EVERYWHERE,
        }
    }
    fn to_input(&self, _values: &[GpuValue], point: P) -> MapResult {
        MapResult::Point(point)
    }
    fn to_output(&self, _values: &[GpuValue], point: P) -> MapResult {
        MapResult::Point(point)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Color, Id};

    /// A straight line from the left, that gets wider from 10 to 20.
    fn line(y: f32, length: f32) -> Stroke {
        let third = length / 3.0;
        let point = |x: f32, width| StrokePoint { path: PathPoint { position: [x, y], handle_in: [-third, 0.0], handle_out: [third, 0.0] }, width };
        let color = Color::Fixed { space: "linear-srgb".into(), rgba: [0.0, 0.0, 0.0, 1.0] };
        Stroke { id: Id::new("s"), color, points: vec![point(0.0, 10.0), point(length, 20.0)], pencil: None, brush: vec![], extra: vec![] }
    }
    fn ends(strokes: &[Stroke]) -> Vec<[f32; 3]> {
        let round = |n: f32| (n * 10.0).round() / 10.0;
        strokes.iter().map(|s| [s.points[0].path.position[0], s.points.last().unwrap().path.position[0], s.points.last().unwrap().width].map(round)).collect()
    }

    #[test]
    fn strokes_appear_along_their_length_in_order() {
        let all = [line(0.0, 300.0), line(50.0, 100.0)];
        let of = |start, end, together, reverse| ends(&drawn(&all, start, end, together, reverse, 0.0));
        assert_eq!(of(0.0, 1.0, false, false), [[0.0, 300.0, 20.0], [0.0, 100.0, 20.0]]);
        assert_eq!(of(0.0, 0.0, false, false).len(), 0);
        // Half of 400 is within the first one, at two thirds of it.
        assert_eq!(of(0.0, 0.5, false, false), [[0.0, 200.0, 16.7]]);
        assert_eq!(of(0.5, 0.875, false, false), [[200.0, 300.0, 20.0], [0.0, 50.0, 15.0]]);
        assert_eq!(of(0.0, 0.5, true, false), [[0.0, 150.0, 15.0], [0.0, 50.0, 15.0]]);
        // The other way round, the last one comes first, from its end.
        assert_eq!(of(0.0, 0.125, false, true), [[50.0, 100.0, 20.0]]);
        assert_eq!(of(0.0, 0.5, false, true), [[200.0, 300.0, 20.0], [0.0, 100.0, 20.0]]);
    }

    #[test]
    fn the_tip_tapers_and_dots_come_when_it_is_their_turn() {
        let all = [line(0.0, 300.0)];
        let tip = drawn(&all, 0.0, 0.5, false, false, 60.0);
        let widths: Vec<(f32, f32)> = tip[0].points.iter().map(|p| (p.path.position[0].round(), p.width.round())).collect();
        assert_eq!(widths, [(0.0, 10.0), (90.0, 13.0), (150.0, 0.0)]);
        // The full width is back at the end, without a jump.
        let last = drawn(&all, 0.0, 0.999, false, false, 60.0);
        assert!(last[0].points.iter().rev().nth(1).unwrap().path.position[0] > 299.0);
        let mut dot = line(0.0, 1.0);
        dot.points.truncate(1);
        let all = [line(0.0, 90.0), dot];
        assert_eq!([0.9, 0.94, 0.96].map(|end| drawn(&all, 0.0, end, false, false, 0.0).len()), [1, 1, 2]);
    }

    #[test]
    fn a_cut_curve_stays_on_the_same_path() {
        let mut curve = line(0.0, 200.0);
        curve.points[0].path.handle_out = [0.0, 150.0];
        curve.points[1].path.handle_in = [80.0, 90.0];
        let whole = pieces(&curve)[0];
        let half = &drawn(&[curve], 0.0, 0.5, false, false, 0.0)[0];
        let cut = pieces(half)[0];
        assert!((cut.lengths()[STEPS] / whole.lengths()[STEPS] - 0.5).abs() < 0.01);
        for i in 0..=10 {
            let p = at(&cut.curve, i as f32 / 10.0);
            let near = (0..=400).map(|n| at(&whole.curve, n as f32 / 400.0)).map(|q| (p[0] - q[0]).hypot(p[1] - q[1])).fold(f32::MAX, f32::min);
            assert!(near < 0.6, "{near}");
        }
    }
}
