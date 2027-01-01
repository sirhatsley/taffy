//! Cuts strokes where an eraser passes over them.
//!
//! A stroke is cut where the eraser covers its centerline. The cut is made wide
//! enough that the round ends left behind just touch the erased area. Brushing
//! past the edge of a thick line does nothing.
//!
//! Every stroke is compared with the eraser's whole path, so the result doesn't
//! depend on how the path was divided into updates.

use super::curve::{P, cubic, distance, length, part, split};
use studio_api::ink;
use studio_model::{Id, Stroke};

/// How much of a stroke goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Amount {
    /// What the eraser passes over.
    Touched,
    /// Everything up to where other strokes cross it.
    ToCrossings,
    Whole,
}

pub struct Eraser {
    amount: Amount,
    /// Places along every stroke, to find where they cross. Only made if needed.
    lines: Vec<Vec<(f64, P)>>,
    radius: f64,
    /// The last position.
    at: Option<P>,
    strokes: Vec<Target>,
    /// Whether anything was cut since `take_news`.
    news: bool,
}

struct Target {
    stroke: Stroke,
    /// `[left, top, right, bottom]`, including the stroke's width.
    bounds: [f64; 4],
    /// Places along the stroke. Made when the eraser first comes near.
    places: Vec<Place>,
    /// What is left of the stroke, once it has been cut.
    left: Option<Vec<Stroke>>,
}

#[derive(Clone, Copy)]
struct Place {
    /// The segment, plus how far along it.
    along: f64,
    position: P,
    /// Half the stroke's width.
    half: f64,
    /// How close the eraser's center has come.
    distance: f64,
}

impl Eraser {
    /// `radius` is in the drawing's own units.
    pub fn new(strokes: &[Stroke], radius: f32) -> Eraser {
        let target = |stroke: &Stroke| {
            let mut bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            for p in &stroke.points {
                let half = f64::from(p.width) / 2.0;
                for handle in [[0.0; 2], p.path.handle_in, p.path.handle_out] {
                    let [x, y] = [0, 1].map(|i| f64::from(p.path.position[i]) + f64::from(handle[i]));
                    bounds = [
                        bounds[0].min(x - half),
                        bounds[1].min(y - half),
                        bounds[2].max(x + half),
                        bounds[3].max(y + half),
                    ];
                }
            }
            Target { stroke: stroke.clone(), bounds, places: vec![], left: None }
        };
        Eraser { amount: Amount::Touched, lines: vec![], radius: f64::from(radius).max(1e-3), at: None, strokes: strokes.iter().map(target).collect(), news: false }
    }

    pub fn with(self, amount: Amount) -> Eraser {
        let lines = if amount == Amount::ToCrossings { self.strokes.iter().map(|t| line(&t.stroke)).collect() } else { vec![] };
        Eraser { amount, lines, ..self }
    }

    /// Moves the eraser in a straight line. Returns whether it cut anything.
    pub fn move_to(&mut self, position: [f32; 2]) -> bool {
        let to = position.map(f64::from);
        let from = self.at.replace(to).unwrap_or(to);
        let mut any = false;
        for (i, target) in self.strokes.iter_mut().enumerate() {
            any |= target.pass(from, to, self.radius, |cuts| match self.amount {
                Amount::Touched => cuts,
                Amount::Whole => vec![[f64::NEG_INFINITY, f64::INFINITY]],
                Amount::ToCrossings => widen(cuts, &crossings(&self.lines, i)),
            });
        }
        self.news |= any;
        any
    }

    /// Whether anything was cut since the last time this was called.
    pub fn take_news(&mut self) -> bool {
        std::mem::take(&mut self.news)
    }

    /// The next move starts somewhere else.
    pub fn lift(&mut self) {
        self.at = None;
    }

    pub fn changed(&self) -> bool {
        self.strokes.iter().any(|t| t.left.is_some())
    }

    /// The drawing's strokes as they are now.
    pub fn strokes(&self) -> Vec<Stroke> {
        self.strokes.iter().flat_map(|t| t.left.as_deref().unwrap_or(std::slice::from_ref(&t.stroke))).cloned().collect()
    }
}

impl Target {
    fn pass(&mut self, from: P, to: P, radius: f64, all: impl Fn(Vec<[f64; 2]>) -> Vec<[f64; 2]>) -> bool {
        let [left, top, right, bottom] = self.bounds;
        let clear = |i: usize, low: f64, high: f64| from[i].max(to[i]) + radius < low || from[i].min(to[i]) - radius > high;
        if clear(0, left, right) || clear(1, top, bottom) {
            return false;
        }
        if self.places.is_empty() {
            self.places = places(&self.stroke, radius);
        }
        let mut closer = false;
        for p in &mut self.places {
            let near = distance(p.position, from, to);
            if near < p.distance {
                // Only the part of the distance that can matter counts as a change.
                closer |= near < radius + p.half;
                p.distance = near;
            }
        }
        if !closer {
            return false;
        }
        let cuts = cuts(&self.places, radius);
        if cuts.is_empty() {
            return false;
        }
        self.left = Some(keep(&self.stroke, &all(cuts)));
        true
    }
}

/// Places along a stroke, close enough together to be joined by straight lines.
fn line(stroke: &Stroke) -> Vec<(f64, P)> {
    let start = stroke.points.first().map(|p| (0.0, p.path.position.map(f64::from)));
    let rest = stroke.points.windows(2).enumerate().flat_map(|(i, pair)| {
        let c = cubic(&pair[0], &pair[1]);
        (1..=16).map(move |n| (i as f64 + f64::from(n) / 16.0, split(c, f64::from(n) / 16.0).0[3]))
    });
    start.into_iter().chain(rest).collect()
}

/// Where other strokes, and the stroke itself, cross a stroke.
fn crossings(lines: &[Vec<(f64, P)>], own: usize) -> Vec<f64> {
    let mut out = vec![];
    let bounds = |line: &[(f64, P)]| {
        line.iter().fold([[f64::MAX; 2], [f64::MIN; 2]], |b, (_, p)| [[b[0][0].min(p[0]), b[0][1].min(p[1])], [b[1][0].max(p[0]), b[1][1].max(p[1])]])
    };
    let apart = |a: &[P; 2], b: &[P; 2]| (0..2).any(|k| a[0][k] > b[1][k] || b[0][k] > a[1][k]);
    let around = bounds(&lines[own]);
    for (other, line) in lines.iter().enumerate() {
        if apart(&around, &bounds(line)) {
            continue;
        }
        for (i, a) in lines[own].windows(2).enumerate() {
            let part = bounds(a);
            for (j, b) in line.windows(2).enumerate() {
                // Parts beside each other always meet.
                if own == other && i.abs_diff(j) < 2 || apart(&part, &bounds(b)) {
                    continue;
                }
                let (p, q) = (a[0].1, b[0].1);
                let (d, e) = ([a[1].1[0] - p[0], a[1].1[1] - p[1]], [b[1].1[0] - q[0], b[1].1[1] - q[1]]);
                let across = d[0] * e[1] - d[1] * e[0];
                if across.abs() < 1e-12 {
                    continue;
                }
                let t = ((q[0] - p[0]) * e[1] - (q[1] - p[1]) * e[0]) / across;
                let u = ((q[0] - p[0]) * d[1] - (q[1] - p[1]) * d[0]) / across;
                if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                    out.push(a[0].0 + (a[1].0 - a[0].0) * t);
                }
            }
        }
    }
    out.sort_by(f64::total_cmp);
    out
}

/// Makes cuts reach the crossings around them.
fn widen(cuts: Vec<[f64; 2]>, crossings: &[f64]) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = vec![];
    for [from, to] in cuts {
        let from = crossings.iter().copied().rfind(|c| *c < from).unwrap_or(f64::NEG_INFINITY);
        let to = crossings.iter().copied().find(|c| *c > to).unwrap_or(f64::INFINITY);
        match out.last_mut() {
            Some(last) if from <= last[1] => last[1] = last[1].max(to),
            _ => out.push([from, to]),
        }
    }
    out
}

fn places(stroke: &Stroke, radius: f64) -> Vec<Place> {
    let place = |along, position, half| Place { along, position, half, distance: f64::INFINITY };
    if let [dot] = &stroke.points[..] {
        return vec![place(0.0, dot.path.position.map(f64::from), f64::from(stroke.width_at(dot)) / 2.0)];
    }
    let mut out = vec![];
    for (i, pair) in stroke.points.windows(2).enumerate() {
        let c = cubic(&pair[0], &pair[1]);
        let around: f64 = c.windows(2).map(|w| length(w[0], w[1])).sum();
        let steps = (around / (radius / 8.0)).ceil().clamp(4.0, 4000.0) as usize;
        let half = [&pair[0], &pair[1]].map(|p| f64::from(stroke.width_at(p)) / 2.0);
        // Each segment starts where the last one ended.
        for step in usize::from(i > 0)..=steps {
            let t = step as f64 / steps as f64;
            out.push(place(i as f64 + t, split(c, t).0[3], half[0] + (half[1] - half[0]) * t));
        }
    }
    out
}

/// The parts to remove, as places along the stroke.
fn cuts(places: &[Place], radius: f64) -> Vec<[f64; 2]> {
    // Below zero where a round end would reach into the erased area.
    let over = |p: &Place| p.distance - radius - p.half;
    let mut out = vec![];
    let mut i = 0;
    while i < places.len() {
        if over(&places[i]) >= 0.0 {
            i += 1;
            continue;
        }
        let first = i;
        while i < places.len() && over(&places[i]) < 0.0 {
            i += 1;
        }
        if !places[first..i].iter().any(|p| p.distance < radius) {
            continue;
        }
        // Where exactly it crosses, between two places.
        let crossing = |outside: &Place, inside: &Place| {
            let (a, b) = (over(outside), over(inside));
            let t = if a.is_finite() { a / (a - b) } else { 1.0 };
            outside.along + (inside.along - outside.along) * t
        };
        let start = if first == 0 { f64::NEG_INFINITY } else { crossing(&places[first - 1], &places[first]) };
        let end = if i == places.len() { f64::INFINITY } else { crossing(&places[i], &places[i - 1]) };
        out.push([start, end]);
    }
    out
}

/// The pieces of a stroke between its cuts.
fn keep(stroke: &Stroke, cuts: &[[f64; 2]]) -> Vec<Stroke> {
    let last = stroke.points.len() as f64 - 1.0;
    let starts = [0.0].into_iter().chain(cuts.iter().map(|c| c[1]));
    let ends = cuts.iter().map(|c| c[0]).chain([last]);
    let mut out: Vec<Stroke> = vec![];
    for (start, end) in starts.zip(ends) {
        if end <= start {
            continue;
        }
        let points = part(&stroke.points, start, end);
        // Crumbs shorter than they are wide would only have to be erased again.
        let long: f64 = points.windows(2).map(|w| cubic(&w[0], &w[1]).windows(2).map(|h| length(h[0], h[1])).sum::<f64>()).sum();
        let wide = points.iter().map(|p| f64::from(stroke.width_at(p))).fold(0.0, f64::max);
        if long < wide / 2.0 {
            continue;
        }
        let id = if out.is_empty() { stroke.id.clone() } else { Id::new("s") };
        // The brush goes on as if the rest was still there.
        let brush = if start > 0.0 { ink::after(stroke, &part(&stroke.points, 0.0, start)) } else { stroke.brush.clone() };
        out.push(Stroke { id, points, brush, ..stroke.clone() });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Color, PathPoint, StrokePoint};

    fn stroke(points: &[([f32; 2], [f32; 2], f32)]) -> Stroke {
        let point = |(position, handle, width): &([f32; 2], [f32; 2], f32)| StrokePoint {
            path: PathPoint { position: *position, handle_in: handle.map(|n| -n), handle_out: *handle },
            width: *width,
        };
        let color = Color::Fixed { space: "linear-srgb".into(), rgba: [0.0, 0.0, 0.0, 1.0] };
        Stroke { id: Id::new("s"), color, points: points.iter().map(point).collect(), pencil: None, brush: vec![], extra: vec![] }
    }
    fn line(width: f32) -> Stroke {
        stroke(&[([0.0, 0.0], [30.0, 0.0], width), ([100.0, 0.0], [30.0, 0.0], width)])
    }
    fn erase(strokes: &[Stroke], radius: f32, path: &[[f32; 2]]) -> Vec<Stroke> {
        let mut e = Eraser::new(strokes, radius);
        for p in path {
            e.move_to(*p);
        }
        e.strokes()
    }
    /// Where a stroke along the x axis starts and ends, counting its round ends.
    fn extent(s: &Stroke) -> [f32; 2] {
        let (a, b) = (s.points.first().unwrap(), s.points.last().unwrap());
        [a.path.position[0] - a.width / 2.0, b.path.position[0] + b.width / 2.0]
    }
    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 0.05 && (a[1] - b[1]).abs() < 0.05
    }

    #[test]
    fn crossing_a_line_leaves_a_gap_as_wide_as_the_eraser() {
        let original = line(4.0);
        let left = erase(std::slice::from_ref(&original), 5.0, &[[40.0, -30.0], [40.0, 30.0]]);
        assert_eq!(left.len(), 2);
        assert!(close(extent(&left[0]), [-2.0, 35.0]) && close(extent(&left[1]), [45.0, 102.0]), "{left:?}");
        assert!(left[0].id == original.id && left[1].id != original.id && left[1].color == original.color);
    }

    #[test]
    fn ends_whole_strokes_and_dots_can_be_removed() {
        let left = erase(&[line(4.0)], 5.0, &[[-3.0, 0.0], [20.0, 0.0]]);
        assert!(left.len() == 1 && close(extent(&left[0]), [25.0, 102.0]), "{left:?}");
        assert!(erase(&[line(4.0)], 5.0, &[[-3.0, 0.0], [103.0, 0.0]]).is_empty());
        let dots = [stroke(&[([0.0, 0.0], [0.0; 2], 6.0)]), stroke(&[([50.0, 0.0], [0.0; 2], 6.0)])];
        assert_eq!(erase(&dots, 5.0, &[[1.0, 1.0]]), dots[1..]);
    }

    #[test]
    fn passing_beside_a_line_changes_nothing() {
        // The eraser covers the line's edge, but not its middle.
        let thick = [line(20.0), line(4.0)];
        let mut e = Eraser::new(&thick, 5.0);
        assert!(!e.move_to([40.0, 12.0]) && !e.move_to([60.0, 12.0]) && !e.changed());
        assert_eq!(e.strokes(), thick);
    }

    #[test]
    fn the_result_does_not_depend_on_how_the_path_is_divided() {
        let strokes = [line(12.0), stroke(&[([0.0, 40.0], [60.0, -90.0], 3.0), ([100.0, 0.0], [10.0, 40.0], 9.0)])];
        let few = erase(&strokes, 6.0, &[[10.0, 2.0], [70.0, 3.0]]);
        let many: Vec<[f32; 2]> = (0..=600).map(|i| [10.0 + i as f32 * 0.1, 2.0 + i as f32 / 600.0]).collect();
        let many = erase(&strokes, 6.0, &many);
        assert_eq!(few.len(), many.len());
        for (a, b) in few.iter().zip(&many) {
            assert_eq!(a.points.len(), b.points.len());
            for (a, b) in a.points.iter().zip(&b.points) {
                assert!(close(a.path.position, b.path.position), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn what_is_left_keeps_its_shape_and_width() {
        let curve = stroke(&[
            ([0.0, 0.0], [40.0, 60.0], 2.0),
            ([100.0, 20.0], [30.0, -50.0], 10.0),
            ([180.0, 90.0], [-20.0, 30.0], 4.0),
        ]);
        let left = erase(std::slice::from_ref(&curve), 4.0, &[[30.0, 20.0], [40.0, 60.0], [140.0, -20.0], [150.0, 60.0]]);
        assert!(left.len() >= 2, "{}", left.len());
        let all = places(&curve, 0.5);
        for p in left.iter().flat_map(|s| places(s, 4.0)) {
            let near = all.iter().min_by(|a, b| length(a.position, p.position).total_cmp(&length(b.position, p.position))).unwrap();
            assert!(length(near.position, p.position) < 0.1 && (near.half - p.half).abs() < 0.05);
        }
        // A whole segment that isn't cut stays exactly the same.
        let end = erase(std::slice::from_ref(&curve), 4.0, &[[0.0, 0.0]]);
        assert_eq!(end[0].points.last().unwrap().path.handle_in, curve.points[2].path.handle_in);
        assert_eq!(end[0].points[1].path.handle_out, curve.points[1].path.handle_out);
    }

    #[test]
    fn whole_strokes_can_go_or_only_what_sticks_out() {
        let cross = |x: f32| stroke(&[([x, -50.0], [0.0, 30.0], 4.0), ([x, 50.0], [0.0, 30.0], 4.0)]);
        let all = [line(4.0), cross(30.0), cross(70.0)];
        let erase = |amount, path: &[[f32; 2]]| {
            let mut e = Eraser::new(&all, 3.0).with(amount);
            for p in path {
                e.move_to(*p);
            }
            e.strokes()
        };
        assert_eq!(erase(Amount::Whole, &[[50.0, 0.0]]), all[1..]);
        // The part between two crossings, and the one after the last.
        let left = erase(Amount::ToCrossings, &[[50.0, 0.0]]);
        let ends = |s: &Stroke| [s.points[0].path.position[0], s.points.last().unwrap().path.position[0]].map(f32::round);
        assert_eq!((left.len(), ends(&left[0]), ends(&left[1])), (4, [0.0, 30.0], [70.0, 100.0]), "{left:?}");
        let left = erase(Amount::ToCrossings, &[[90.0, 0.0]]);
        assert_eq!((left.len(), ends(&left[0])), (3, [0.0, 70.0]));
    }
}
