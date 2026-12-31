//! Drawing cartoon shapes from code: smooth outlines, and ink lines that stop
//! where another shape is in front.

use studio_model::{Color, Fill, Id, PathPoint, Stroke, StrokePoint};

pub type P = [f32; 2];
pub type Outline = Vec<PathPoint>;

/// A point of an outline that is smooth, or a corner.
#[derive(Clone, Copy)]
pub struct Dot(pub P, pub bool);
pub const fn s(x: f32, y: f32) -> Dot {
    Dot([x, y], false)
}
pub const fn c(x: f32, y: f32) -> Dot {
    Dot([x, y], true)
}

pub fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
pub fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
pub fn scale(a: P, n: f32) -> P {
    [a[0] * n, a[1] * n]
}
fn length(a: P) -> f32 {
    a[0].hypot(a[1])
}
fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn unit(a: P) -> P {
    scale(a, 1.0 / length(a).max(1e-6))
}
/// Turns clockwise as seen on the page.
pub fn turn(a: P, degrees: f32) -> P {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [a[0] * cos - a[1] * sin, a[0] * sin + a[1] * cos]
}

/// A closed outline through some points.
pub fn shape(dots: &[Dot]) -> Outline {
    let n = dots.len();
    let point = |i: usize| {
        let (before, Dot(at, corner), after) = (dots[(i + n - 1) % n].0, dots[i], dots[(i + 1) % n].0);
        if corner {
            return PathPoint { position: at, handle_in: scale(sub(before, at), 0.3), handle_out: scale(sub(after, at), 0.3) };
        }
        let along = unit(sub(after, before));
        let handle = |to: P| length(sub(to, at)) / 3.0;
        PathPoint { position: at, handle_in: scale(along, -handle(before)), handle_out: scale(along, handle(after)) }
    };
    (0..n).map(point).collect()
}

pub fn oval(center: P, radius: P, degrees: f32) -> Outline {
    const ROUND: f32 = 0.5523;
    let at = |x: f32, y: f32| turn([x * radius[0], y * radius[1]], degrees);
    [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)]
        .map(|(x, y)| {
            let handle = scale(at(-y, x), ROUND);
            PathPoint { position: add(center, at(x, y)), handle_in: scale(handle, -1.0), handle_out: handle }
        })
        .to_vec()
}

/// The same outline turned and moved, with its origin at `to`.
pub fn put(outline: &[PathPoint], size: f32, degrees: f32, to: P) -> Outline {
    let way = |a: P| turn(scale(a, size), degrees);
    let one = |p: &PathPoint| PathPoint { position: add(to, way(p.position)), handle_in: way(p.handle_in), handle_out: way(p.handle_out) };
    outline.iter().map(one).collect()
}

/// A place along a smooth line through points, and the direction there. `t` goes
/// from 0 to 1 over the whole line.
pub fn along(line: &[P], t: f32) -> (P, P) {
    let last = line.len() - 1;
    let t = t.clamp(0.0, 1.0) * last as f32;
    let i = (t as usize).min(last - 1);
    let u = t - i as f32;
    let (a, b) = (line[i], line[i + 1]);
    let way = |i: usize| {
        let (from, to) = (i.saturating_sub(1), (i + 1).min(last));
        scale(sub(line[to], line[from]), 1.0 / (to - from) as f32)
    };
    let (m, n) = (way(i), way(i + 1));
    let (u2, u3) = (u * u, u * u * u);
    let mix = |w: [f32; 4]| add(add(scale(a, w[0]), scale(m, w[1])), add(scale(b, w[2]), scale(n, w[3])));
    let at = mix([2.0 * u3 - 3.0 * u2 + 1.0, u3 - 2.0 * u2 + u, 3.0 * u2 - 2.0 * u3, u3 - u2]);
    (at, unit(mix([6.0 * u2 - 6.0 * u, 3.0 * u2 - 4.0 * u + 1.0, 6.0 * u - 6.0 * u2, 3.0 * u2 - 2.0 * u])))
}

/// Part of a limb: what lies between two places along its middle line and two
/// places across it. -1 is the left edge when looking along the line, and 1 is
/// the right edge. `width` gives the whole width at a place.
pub fn band(line: &[P], width: &dyn Fn(f32) -> f32, [from, to]: [f32; 2], [left, right]: [f32; 2]) -> Outline {
    const STEPS: usize = 7;
    let edge = |t: f32, side: f32| {
        let (at, way) = along(line, t);
        add(at, scale([-way[1], way[0]], side * width(t) / 2.0))
    };
    let t = |i: usize| from + (to - from) * i as f32 / STEPS as f32;
    let one = |side: f32| {
        let mut dots: Vec<Dot> = vec![];
        for i in 0..=STEPS {
            // Inside a sharp bend the edge would go back and make a loop.
            let (to, (_, way)) = (edge(t(i), side), along(line, t(i)));
            while dots.last().is_some_and(|d| dot(sub(to, d.0), way) < 3.0) && dots.len() > 1 {
                dots.pop();
            }
            dots.push(Dot(to, i == 0 || i == STEPS));
        }
        dots
    };
    let mut dots = one(left);
    dots.extend(one(right).into_iter().rev());
    shape(&dots)
}

/// Shapes from back to front. Lines are drawn on top of all fills, so what is
/// hidden behind a later shape is left out.
#[derive(Default)]
pub struct Ink {
    fills: Vec<(Outline, Color)>,
    /// Outlines to draw, and how many fills are behind them.
    lines: Vec<(Vec<P>, f32, usize)>,
    /// Shapes that hide the lines behind them, and their place among the fills.
    covers: Vec<(Vec<P>, usize)>,
    marks: Vec<Stroke>,
}

impl Ink {
    /// Only color, for shades and patterns.
    pub fn paint(&mut self, outline: Outline, color: &Color) {
        self.fills.push((outline, color.clone()));
    }
    /// Color with a line around it.
    pub fn draw(&mut self, outline: Outline, color: &Color, width: f32) {
        let flat = flatten(&outline);
        self.paint(outline, color);
        self.covers.push((flat.clone(), self.fills.len()));
        self.lines.push((flat, width, self.fills.len()));
    }
    /// A free line that tapers at both ends.
    pub fn mark(&mut self, points: &[P], width: f32, color: &Color) {
        self.marks.push(stroke(points, &|t| width * (0.3 + 0.7 * (t * std::f32::consts::PI).sin()), color));
    }

    pub fn finish(self, line: &Color) -> (Vec<Fill>, Vec<Stroke>) {
        let fills = self.fills.into_iter().map(|(outline, color)| Fill { id: Id::new("f"), color, contours: vec![outline], extra: vec![] });
        let mut strokes = vec![];
        for (points, width, place) in &self.lines {
            let over: Vec<&Vec<P>> = self.covers.iter().filter(|c| c.1 > *place).map(|c| &c.0).collect();
            for run in visible(points, &over) {
                strokes.push(outline_stroke(&run, *width, line));
            }
        }
        strokes.extend(self.marks);
        (fills.collect(), strokes)
    }
}

/// Points close together along a closed outline. The first one isn't repeated.
fn flatten(outline: &[PathPoint]) -> Vec<P> {
    let mut out = vec![];
    for (i, a) in outline.iter().enumerate() {
        let b = &outline[(i + 1) % outline.len()];
        let (p, q) = (add(a.position, a.handle_out), add(b.position, b.handle_in));
        let steps = (length(sub(b.position, a.position)) / 2.0).clamp(6.0, 200.0) as usize;
        out.extend((0..steps).map(|k| {
            let t = k as f32 / steps as f32;
            let u = 1.0 - t;
            add(add(scale(a.position, u * u * u), scale(p, 3.0 * u * u * t)), add(scale(q, 3.0 * u * t * t), scale(b.position, t * t * t)))
        }));
    }
    out
}

fn inside(shape: &[P], p: P) -> bool {
    let mut odd = false;
    for (i, a) in shape.iter().enumerate() {
        let b = shape[(i + 1) % shape.len()];
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            odd = !odd;
        }
    }
    odd
}

/// The parts of a closed outline that nothing hides, cut at corners. Each is a
/// line of points close together. One that goes all the way round ends where it
/// starts.
fn visible(points: &[P], over: &[&Vec<P>]) -> Vec<Vec<P>> {
    let n = points.len();
    let at = |i: usize| points[i % n];
    let shown: Vec<bool> = points.iter().map(|p| !over.iter().any(|o| inside(o, *p))).collect();
    let corner = |i: usize| {
        let (a, b) = (unit(sub(at(i), at(i + n - 1))), unit(sub(at(i + 1), at(i))));
        dot(a, b) < 0.8
    };
    let Some(first) = (0..n).find(|i| shown[*i] && (!shown[(i + n - 1) % n] || corner(*i))) else {
        return if shown[0] { vec![(0..=n).map(at).collect()] } else { vec![] };
    };
    let (mut runs, mut run) = (vec![], vec![]);
    for i in first..=first + n {
        if shown[i % n] {
            run.push(at(i));
        }
        if !shown[i % n] || i > first && corner(i % n) || i == first + n {
            let done = std::mem::take(&mut run);
            if done.windows(2).map(|w| length(sub(w[1], w[0]))).sum::<f32>() > 6.0 {
                runs.push(done);
            }
            if shown[i % n] {
                run.push(at(i));
            }
        }
    }
    runs
}

/// Ink for a run of points: heavier below than above, and thin at open ends.
fn outline_stroke(run: &[P], width: f32, color: &Color) -> Stroke {
    let closed = run.first() == run.last();
    let total: f32 = run.windows(2).map(|w| length(sub(w[1], w[0]))).sum();
    let count = (total / 24.0).round().clamp(2.0, 60.0) as usize;
    let mut points = vec![run[0]];
    let mut gone = 0.0;
    for w in run.windows(2) {
        gone += length(sub(w[1], w[0]));
        if points.len() < count && gone >= total * points.len() as f32 / count as f32 {
            points.push(w[1]);
        }
    }
    points.push(run[run.len() - 1]);
    let ends = move |t: f32| if closed { 1.0 } else { (0.5 + (t.min(1.0 - t) * total / 45.0)).min(1.0) };
    stroke(&points, &|t| width * ends(t), color)
}

/// A smooth stroke through points.
fn stroke(points: &[P], width: &dyn Fn(f32) -> f32, color: &Color) -> Stroke {
    let last = points.len() - 1;
    let closed = last > 2 && points[0] == points[last];
    let point = |i: usize| {
        let (before, after) = match i {
            0 if closed => (points[last - 1], points[1]),
            i if closed && i == last => (points[last - 1], points[1]),
            i => (points[i.saturating_sub(1)], points[(i + 1).min(last)]),
        };
        let way = unit(sub(after, before));
        let handle = |to: P| scale(way, length(sub(to, points[i])) / 3.0);
        let path = PathPoint { position: points[i], handle_in: scale(handle(before), -1.0), handle_out: handle(after) };
        StrokePoint { path, width: width(i as f32 / last as f32) }
    };
    Stroke { id: Id::new("s"), color: color.clone(), points: (0..=last).map(point).collect(), pencil: None, brush: vec![], extra: vec![] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_stop_where_a_later_shape_covers_them() {
        let color = Color::Named { model: Id::new("cm"), color: Id::new("k") };
        let square = |x: f32| shape(&[c(x, 0.0), c(x + 100.0, 0.0), c(x + 100.0, 100.0), c(x, 100.0)]);
        let mut ink = Ink::default();
        ink.draw(square(0.0), &color, 4.0);
        ink.draw(square(50.0), &color, 4.0);
        let (fills, strokes) = ink.finish(&color);
        // Three sides of the first are seen, and all four of the second.
        assert_eq!((fills.len(), strokes.len()), (2, 7));
        let ends = strokes[..3].iter().flat_map(|s| &s.points).map(|p| p.path.position[0]);
        assert!(ends.fold(0.0, f32::max) <= 50.0);
    }
}
