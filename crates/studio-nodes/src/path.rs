//! A peg that travels along a path.

use studio_api::{Description, Interact};
use studio_api::icons;
use studio_api::node::{
    Action, Changes, Data, Drag, Eval, Field, FieldInput, FieldKind, Handle, Line, Look, NodeType, Overlay, PegValue, Pointer, Role, Setting,
    Socket, Style, Tool, ValueType,
};
use studio_model::json::Value;

/// Gives the place of something that moves along a Bézier path. How far it is
/// along the path is a setting with keyframes, like any other.
///
/// The path is saved as `path`: for each point its position, and where its two
/// handles are from there.
pub struct PathPeg;

const DRAW: &str = "draw";
const POINTS: &str = "points";

type P = [f32; 2];

/// A point of the path, and the way to the handles before and after it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Knot {
    at: P,
    before: P,
    after: P,
}

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn scale(a: P, n: f32) -> P {
    [a[0] * n, a[1] * n]
}
fn length(a: P) -> f32 {
    a[0].hypot(a[1])
}
fn mix(a: P, b: P, t: f32) -> P {
    add(a, scale(sub(b, a), t))
}

fn numbers(eval: &Eval, name: &str) -> Vec<f32> {
    let all = eval.value(name).and_then(|v| v.as_array().ok()).unwrap_or_default();
    all.iter().filter_map(|n| n.as_float().ok()).collect()
}
fn saved(all: impl IntoIterator<Item = f32>) -> Value {
    Value::Array(all.into_iter().map(|n| Value::float((n * 1000.0).round() / 1000.0 + 0.0)).collect())
}
fn write(path: &[Knot]) -> Value {
    saved(path.iter().flat_map(|k| [k.at, k.before, k.after].concat()))
}

/// A point of a path that is being drawn, and whether its handles are to stay as
/// they are. The others are worked out, so that the path has no corners.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Draft {
    knot: Knot,
    own: bool,
}

fn drafts(eval: &Eval) -> Vec<Draft> {
    let one = |n: &[f32; 7]| Draft { knot: Knot { at: [n[0], n[1]], before: [n[2], n[3]], after: [n[4], n[5]] }, own: n[6] != 0.0 };
    numbers(eval, "draft").as_chunks().0.iter().map(one).collect()
}
fn write_drafts(all: &[Draft]) -> Value {
    saved(all.iter().flat_map(|d| [&d.knot.at[..], &d.knot.before, &d.knot.after, &[f32::from(u8::from(d.own))]].concat()))
}

/// The finished path, where points without handles of their own got some.
fn smooth(all: &[Draft], closed: bool) -> Vec<Knot> {
    let count = all.len();
    let near = |i: usize, by: isize| {
        let j = i as isize + by;
        if closed { Some(all[j.rem_euclid(count as isize) as usize].knot.at) } else { usize::try_from(j).ok().and_then(|j| all.get(j)).map(|d| d.knot.at) }
    };
    let knot = |(i, d): (usize, &Draft)| {
        if d.own || count < 2 {
            return d.knot;
        }
        let at = d.knot.at;
        let (Some(a), Some(b)) = (near(i, -1), near(i, 1)) else {
            // At the ends, towards the only neighbor.
            let other = near(i, 1).or(near(i, -1)).unwrap_or(at);
            let way = scale(sub(other, at), 1.0 / 3.0);
            return Knot { at, before: scale(way, if near(i, 1).is_some() { -1.0 } else { 1.0 }), after: scale(way, if near(i, 1).is_some() { 1.0 } else { -1.0 }) };
        };
        let along = sub(b, a);
        let whole = length(along);
        if whole < 1e-3 {
            return d.knot;
        }
        // Each handle is as long as fits its side.
        let handle = |to: P| length(sub(to, at)) / 3.0 / whole;
        Knot { at, before: scale(along, -handle(a)), after: scale(along, handle(b)) }
    };
    all.iter().enumerate().map(knot).collect()
}

/// How finely each part of a path is measured.
const STEPS: usize = 32;

/// A path that can be asked for places.
struct Path {
    parts: Vec<[P; 4]>,
    /// How long everything is up to each step.
    lengths: Vec<f32>,
    closed: bool,
}

/// A place on a part of a path: which one, and how far through it.
type Place = (usize, f32);

fn on(c: &[P; 4], t: f32) -> P {
    let (a, b, d) = (mix(c[0], c[1], t), mix(c[1], c[2], t), mix(c[2], c[3], t));
    mix(mix(a, b, t), mix(b, d, t), t)
}

impl Path {
    /// `None` with fewer than two points.
    fn new(knots: &[Knot], closed: bool) -> Option<Path> {
        if knots.len() < 2 {
            return None;
        }
        let part = |a: &Knot, b: &Knot| [a.at, add(a.at, a.after), add(b.at, b.before), b.at];
        let mut parts: Vec<[P; 4]> = knots.windows(2).map(|w| part(&w[0], &w[1])).collect();
        if closed {
            parts.push(part(&knots[knots.len() - 1], &knots[0]));
        }
        let mut lengths = vec![0.0];
        let (mut sum, mut last) = (0.0, parts[0][0]);
        for part in &parts {
            for i in 1..=STEPS {
                let next = on(part, i as f32 / STEPS as f32);
                sum += length(sub(next, last));
                lengths.push(sum);
                last = next;
            }
        }
        Some(Path { parts, lengths, closed })
    }
    fn whole(&self) -> f32 {
        self.lengths[self.lengths.len() - 1]
    }

    /// Where something is after a share of the way, from 0 to 1. Going round
    /// twice is possible if the path is closed.
    fn place(&self, share: f32, even: bool) -> Place {
        let share = if self.closed && !(0.0..=1.0).contains(&share) { share.rem_euclid(1.0) } else { share.clamp(0.0, 1.0) };
        let steps = self.parts.len() * STEPS;
        let step = if even && self.whole() > 0.0 {
            let wanted = share * self.whole();
            let i = self.lengths.partition_point(|l| *l < wanted).clamp(1, steps);
            let gap = self.lengths[i] - self.lengths[i - 1];
            i as f32 - 1.0 + if gap > 0.0 { ((wanted - self.lengths[i - 1]) / gap).clamp(0.0, 1.0) } else { 1.0 }
        } else {
            share * steps as f32
        };
        let part = ((step / STEPS as f32) as usize).min(self.parts.len() - 1);
        (part, step / STEPS as f32 - part as f32)
    }
    /// The other way round: which share of the way a place is.
    fn share(&self, (part, t): Place, even: bool) -> f32 {
        let step = (part as f32 + t) * STEPS as f32;
        if !even || self.whole() <= 0.0 {
            return step / (self.parts.len() * STEPS) as f32;
        }
        let i = (step as usize).min(self.lengths.len() - 2);
        (self.lengths[i] + (self.lengths[i + 1] - self.lengths[i]) * (step - i as f32)) / self.whole()
    }
    fn at(&self, (part, t): Place) -> P {
        on(&self.parts[part], t)
    }
    /// The direction in degrees, clockwise on the screen.
    fn angle(&self, (part, t): Place) -> f32 {
        // Without a handle, a curve has no direction right at its end.
        let (from, to) = ((t - 0.01).max(0.0), (t + 0.01).min(1.0));
        let way = sub(on(&self.parts[part], to), on(&self.parts[part], from));
        way[1].atan2(way[0]).to_degrees()
    }
    /// The nearest place to a point, and how far away it is.
    fn nearest(&self, p: P) -> (Place, f32) {
        let away = |place: Place| length(sub(self.at(place), p));
        let all = (0..self.parts.len()).flat_map(|part| (0..=STEPS).map(move |i| (part, i as f32 / STEPS as f32)));
        let mut best = all.min_by(|a, b| away(*a).total_cmp(&away(*b))).unwrap_or((0, 0.0));
        let mut reach = 1.0 / STEPS as f32;
        for _ in 0..12 {
            reach /= 2.0;
            for t in [best.1 - reach, best.1 + reach] {
                let other = (best.0, t.clamp(0.0, 1.0));
                if away(other) < away(best) {
                    best = other;
                }
            }
        }
        (best, away(best))
    }
    fn line(&self) -> Vec<P> {
        let all = self.parts.iter().enumerate().flat_map(|(i, c)| (usize::from(i > 0)..=STEPS / 2).map(move |s| on(c, s as f32 / (STEPS / 2) as f32)));
        all.collect()
    }
}

fn knots(eval: &Eval) -> Vec<Knot> {
    let one = |n: &[f32; 6]| Knot { at: [n[0], n[1]], before: [n[2], n[3]], after: [n[4], n[5]] };
    numbers(eval, "path").as_chunks().0.iter().map(one).collect()
}
fn closed(eval: &Eval) -> bool {
    eval.switch("closed", false)
}
fn even(eval: &Eval) -> bool {
    eval.switch("even", true)
}
fn path(eval: &Eval) -> Option<Path> {
    Path::new(&knots(eval), closed(eval))
}
/// From 0 to 1.
fn progress(eval: &Eval, frame: i32) -> f32 {
    eval.number_on("progress", 0.0, frame) / 100.0
}
fn peg(eval: &Eval, path: &Path) -> PegValue {
    let place = path.place(progress(eval, eval.frame), even(eval));
    let along = if eval.switch("turns", true) { path.angle(place) } else { 0.0 };
    PegValue { at: path.at(place), angle: along + eval.number("rotation", 0.0), scale: eval.number("scale", 1.0).max(0.001) }
}

/// Whether two handles make a straight line through their point.
fn straight(k: &Knot) -> bool {
    let (a, b) = (length(k.before), length(k.after));
    a > 0.0 && b > 0.0 && (k.before[0] * k.after[1] - k.before[1] * k.after[0]).abs() < 0.02 * a * b && k.before[0] * k.after[0] + k.before[1] * k.after[1] < 0.0
}

/// How close to something counts as on it, in points on the screen.
const REACH: f32 = 11.0;
/// The most frames that get a mark on the path.
const MARKS: i32 = 600;

/// The handles are numbered: first the peg, and then three for each point.
const FIRST: usize = 1;

impl NodeType for PathPeg {
    fn describe(&self) -> Description {
        Description {
            label: "Path Peg".into(),
            group: "Pegs".into(),
            about: "A peg that travels along a path that you draw".into(),
            outputs: const {
                &[
                    Socket::new("peg", "Peg", ValueType::Peg),
                    Socket::new("position", "Position", ValueType::Point),
                    Socket::new("angle", "Angle", ValueType::Number),
                ]
            }.into(),
            settings: const {
                &[
                    Setting::slider("progress", "Progress", 0.0, 0.0, 100.0).hint("How far along the path the peg is, as a percentage. Give it keyframes to make it travel"),
                    Setting::switch("even", "Even speed", true).hint("Goes by the length of the path. Without this, each part between two points takes the same time"),
                    Setting::switch("turns", "Turn along", true).hint("Turns with the direction of the path"),
                    Setting::switch("closed", "Closed", false).hint("Goes back to the start of the path"),
                    Setting::number("rotation", "Rotation", 0.0, 0.25).hint("Added to the direction of the path"),
                    Setting::number("scale", "Scale", 1.0, 0.005),
                ]
            }.into(),
            tools: const {
                &[
                    Tool::new(
                        DRAW,
                        "Draw path",
                        "Click to add points, or drag to pull out handles. Shift+click makes a corner. Click the first point to close the path. Enter or a double-click finishes, Esc cancels",
                        icons::PATH,
                    ),
                    Tool::new(POINTS, "Add or remove points", "Click the path to add a point, or beyond it to go on. Double-click a point to remove it. Esc or the button again stops", icons::POINTS),
                ]
            }.into(),
            ..Description::new("core.pathPeg", Role::Value)
        }
    }
    fn output(&self, eval: &Eval, name: &str) -> Option<Data> {
        let peg = peg(eval, &path(eval)?);
        Some(match name {
            "peg" => Data::Peg(peg),
            "position" => Data::Point(peg.at),
            "angle" => Data::Number(peg.angle),
            _ => return None,
        })
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for PathPeg {
    fn first_tool(&self, eval: &Eval) -> Option<&'static str> {
        (knots(eval).len() < 2).then_some(DRAW)
    }
    fn pointer(&self, eval: &Eval, pointer: &Pointer) -> Changes {
        let near = |p: P| length(sub(pointer.at, p)) < REACH * eval.unit;
        match eval.tool {
            Some(DRAW) => {
                let mut all = drafts(eval);
                let finish = |all: &[Draft], closed: bool| {
                    let done = Changes::none().save("path", write(&smooth(all, closed))).save("closed", Value::Bool(closed)).remove("draft").switch_to(None);
                    Changes { label: Some("Draw path"), ..done }
                };
                match pointer.action {
                    Action::Press if all.len() > 2 && near(all[0].knot.at) => finish(&all, true),
                    Action::Press => {
                        all.push(Draft { knot: Knot { at: pointer.at, ..Knot::default() }, own: pointer.shift });
                        Changes::none().save("draft", write_drafts(&all))
                    }
                    Action::Drag => {
                        let Some(last) = all.last_mut() else { return Changes::none() };
                        let way = sub(pointer.at, last.knot.at);
                        // A shaky click isn't a drag.
                        if length(way) < 4.0 * eval.unit && !last.own {
                            return Changes::none();
                        }
                        *last = Draft { knot: Knot { after: way, before: scale(way, -1.0), ..last.knot }, own: true };
                        Changes::none().save("draft", write_drafts(&all))
                    }
                    Action::DoublePress | Action::Accept if all.len() > 1 => finish(&all, false),
                    Action::Cancel => Changes::none().remove("draft").switch_to(None),
                    _ => Changes::none(),
                }
            }
            Some(POINTS) => {
                let mut all = knots(eval);
                match pointer.action {
                    Action::Cancel | Action::Accept => Changes::none().switch_to(None),
                    Action::DoublePress => {
                        let Some(i) = all.iter().position(|k| near(k.at)) else { return Changes::none() };
                        if all.len() < 3 {
                            return Changes::say("A path needs at least two points. Draw path makes a new one");
                        }
                        all.remove(i);
                        Changes::none().save("path", write(&all))
                    }
                    Action::Press => {
                        let Some(path) = path(eval) else { return Changes::none() };
                        let ((part, t), away) = path.nearest(pointer.at);
                        if away < REACH * eval.unit {
                            let c = path.parts[part];
                            let (ab, bc, cd) = (mix(c[0], c[1], t), mix(c[1], c[2], t), mix(c[2], c[3], t));
                            let (abc, bcd) = (mix(ab, bc, t), mix(bc, cd, t));
                            let at = mix(abc, bcd, t);
                            let next = (part + 1) % all.len();
                            all[part].after = sub(ab, c[0]);
                            all[next].before = sub(cd, c[3]);
                            all.insert(part + 1, Knot { at, before: sub(abc, at), after: sub(bcd, at) });
                        } else if path.closed {
                            return Changes::none();
                        } else {
                            let last = all[all.len() - 1].at;
                            let way = scale(sub(pointer.at, last), 1.0 / 3.0);
                            all.push(Knot { at: pointer.at, before: scale(way, -1.0), after: way });
                        }
                        Changes::none().save("path", write(&all))
                    }
                    _ => Changes::none(),
                }
            }
            _ => Changes::none(),
        }
    }
    fn overlay(&self, eval: &Eval) -> Overlay {
        let line = |points: Vec<P>, style| Line { points, style };
        if eval.tool == Some(DRAW) {
            let all = drafts(eval);
            let mut shown = all.clone();
            let to_first = eval.pointer.is_some_and(|p| all.len() > 2 && length(sub(p, all[0].knot.at)) < REACH * eval.unit);
            let next = eval.pointer.filter(|p| !to_first && all.last().is_some_and(|l| length(sub(*p, l.knot.at)) > eval.unit));
            shown.extend(next.map(|at| Draft { knot: Knot { at, ..Knot::default() }, own: false }));
            let mut lines: Vec<Line> = Path::new(&smooth(&shown, to_first), to_first).map(|p| line(p.line(), Style::Main)).into_iter().collect();
            for (i, d) in all.iter().enumerate() {
                // Not handles, since a press on the first one closes the path.
                let r = eval.unit * if i == 0 { 5.0 } else { 3.5 };
                let corner = |x: f32, y: f32| add(d.knot.at, [x * r, y * r]);
                lines.push(line(vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0), corner(-1.0, -1.0)], Style::Drawn));
                if d.own && length(d.knot.after) > 0.0 {
                    lines.push(line(vec![add(d.knot.at, d.knot.before), add(d.knot.at, d.knot.after)], Style::Thin));
                }
            }
            return Overlay { lines, handles: vec![] };
        }
        let Some(path) = path(eval) else { return Overlay::default() };
        let mut lines = vec![line(path.line(), Style::Main)];
        // Where it is on each frame. Marks that are close together are slow.
        if eval.key_count("progress") > 0 || eval.is_connected("progress") {
            let mut last = None;
            for frame in 0..eval.length().min(MARKS) {
                let place = path.place(progress(eval, frame), even(eval));
                let at = path.at(place);
                if last.is_some_and(|l| length(sub(at, l)) < 0.5 * eval.unit) {
                    continue;
                }
                last = Some(at);
                let (sin, cos) = path.angle(place).to_radians().sin_cos();
                let side = scale([-sin, cos], 4.0 * eval.unit);
                lines.push(line(vec![sub(at, side), add(at, side)], Style::Thin));
            }
        }
        let mut handles = vec![];
        for (i, k) in knots(eval).iter().enumerate() {
            for (n, way) in [(1, k.after), (2, k.before)] {
                // The ones at the ends that do nothing are left out.
                let used = path.closed || !(n == 2 && i == 0 || n == 1 && i + 1 == path.parts.len() + 1);
                if used && length(way) > 0.0 {
                    let label = "Change the direction. Ctrl moves only this side";
                    handles.push(Handle { from: Some(k.at), ..Handle::new(FIRST + i * 3 + n, add(k.at, way), Look::Direction, label) });
                }
            }
            handles.push(Handle::new(FIRST + i * 3, k.at, Look::Point, "Move this point. Ctrl pulls out new handles"));
        }
        // In front of the point that it may be on.
        let peg = peg(eval, &path);
        let (sin, cos) = peg.angle.to_radians().sin_cos();
        let tip = add(peg.at, scale([cos, sin], 26.0 * eval.unit));
        lines.push(line(vec![peg.at, tip], Style::Closed));
        if eval.tool.is_none() {
            handles.push(Handle::new(0, peg.at, Look::Peg, "Drag along the path to change the progress"));
        }
        Overlay { lines, handles }
    }
    fn drag(&self, eval: &Eval, drag: &Drag) -> Changes {
        if drag.handle == 0 {
            let Some(path) = path(eval) else { return Changes::none() };
            let share = path.share(path.nearest(drag.to).0, even(eval));
            return Changes::numbers([("progress", (share * 1000.0).round() / 10.0)]);
        }
        let (i, part) = ((drag.handle - FIRST) / 3, (drag.handle - FIRST) % 3);
        let mut all = knots(eval);
        let Some(k) = all.get_mut(i) else { return Changes::none() };
        let way = sub(drag.to, k.at);
        match part {
            0 if drag.ctrl => (k.after, k.before) = (way, scale(way, -1.0)),
            0 => k.at = drag.to,
            _ => {
                // The other one turns along if they made a straight line.
                let line = straight(k) && !drag.ctrl;
                let (own, other) = if part == 1 { (&mut k.after, &mut k.before) } else { (&mut k.before, &mut k.after) };
                *own = way;
                if line && length(way) > 0.0 {
                    *other = scale(way, -length(*other) / length(way));
                }
            }
        }
        Changes { label: Some("Change path"), ..Changes::none().save("path", write(&all)) }
    }
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        let ready = knots(eval).len() > 1;
        let hint = "Travel the path from its other end";
        vec![Field { id: "reverse".into(), label: "Reverse".into(), hint: hint.into(), kind: FieldKind::Button { enabled: ready, warn: false } }]
    }
    fn field(&self, eval: &Eval, id: &str, _input: &FieldInput) -> Changes {
        if id != "reverse" {
            return Changes::none();
        }
        let all: Vec<Knot> = knots(eval).into_iter().rev().map(|k| Knot { before: k.after, after: k.before, ..k }).collect();
        Changes::none().save("path", write(&all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(at: P) -> Draft {
        Draft { knot: Knot { at, ..Knot::default() }, own: false }
    }

    #[test]
    fn progress_goes_by_length_or_by_points() {
        // A short part, and one nine times as long.
        let knots = smooth(&[draft([0.0, 0.0]), draft([10.0, 0.0]), draft([100.0, 0.0])], false);
        let path = Path::new(&knots, false).unwrap();
        assert!((path.whole() - 100.0).abs() < 0.1);
        let x = |share: f32, even: bool| path.at(path.place(share, even))[0];
        assert!((x(0.5, true) - 50.0).abs() < 0.1 && (x(0.5, false) - 10.0).abs() < 0.1);
        assert_eq!((x(0.0, true), x(-1.0, true)), (0.0, 0.0));
        assert!((x(1.0, true) - 100.0).abs() < 1e-3 && (x(7.0, true) - 100.0).abs() < 1e-3);
        for share in [0.0, 0.13, 0.5, 0.99, 1.0] {
            for even in [true, false] {
                assert!((path.share(path.place(share, even), even) - share).abs() < 1e-3);
                let (place, away) = path.nearest([x(share, even), 3.0]);
                assert!((path.share(place, even) - share).abs() < 0.01 && (away - 3.0).abs() < 0.01);
            }
        }
        assert!(Path::new(&knots[..1], true).is_none());
    }

    #[test]
    fn a_closed_path_goes_round_and_turns() {
        let corners = [[0.0, -50.0], [50.0, 0.0], [0.0, 50.0], [-50.0, 0.0]].map(draft);
        let path = Path::new(&smooth(&corners, true), true).unwrap();
        // Close to a circle, clockwise from the top.
        assert!((path.whole() / 314.0 - 1.0).abs() < 0.06, "{}", path.whole());
        for (share, at, angle) in [(0.0, [0.0, -50.0], 0.0), (0.25, [50.0, 0.0], 90.0), (1.5, [0.0, 50.0], 180.0), (-0.25, [-50.0, 0.0], -90.0)] {
            let place = path.place(share, true);
            assert!(length(sub(path.at(place), at)) < 0.5, "{share}");
            assert!(((path.angle(place) - angle + 180.0).rem_euclid(360.0) - 180.0).abs() < 3.0, "{share}: {}", path.angle(place));
        }
    }
}
