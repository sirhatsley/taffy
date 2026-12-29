//! Turns pen samples into a stroke with few points.
//!
//! This is the usual least-squares method for Bézier curves (Schneider, 1990),
//! with two additions: sharp corners are kept, and a curve is also split where
//! the width doesn't change evenly along it.

use studio_model::{PathPoint, StrokePoint};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub position: [f32; 2],
    pub width: f32,
}

type P = [f64; 2];

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: P, b: P, scale: f64) -> P {
    [a[0] + b[0] * scale, a[1] + b[1] * scale]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn length(a: P) -> f64 {
    a[0].hypot(a[1])
}
fn unit(a: P) -> P {
    let n = length(a);
    if n > 0.0 { [a[0] / n, a[1] / n] } else { [0.0; 2] }
}

/// Turning more than this within a short distance makes a corner.
const CORNER: f64 = 1.2;

/// Fits a stroke to samples. No sample ends up further than about `tolerance`
/// from the stroke's centerline.
pub fn fit(samples: &[Sample], tolerance: f32) -> Vec<StrokePoint> {
    let tolerance = f64::from(tolerance);
    let mut points: Vec<(P, f64)> = vec![];
    for s in samples {
        let p = s.position.map(f64::from);
        match points.last_mut() {
            // A pen that rests in place keeps its heaviest width.
            Some(last) if length(sub(p, last.0)) < tolerance * 0.1 => last.1 = last.1.max(s.width.into()),
            _ => points.push((p, s.width.into())),
        }
    }
    let point = |p: &(P, f64)| StrokePoint {
        path: PathPoint { position: p.0.map(|n| n as f32), ..Default::default() },
        width: p.1 as f32,
    };
    let Some(first) = points.first() else { return vec![] };
    let mut out = vec![point(first)];
    if points.len() == 1 {
        return out;
    }
    let mut fit = Fit { points: &points, tolerance, out: &mut out };
    let mut from = 0;
    for corner in corners(&points, tolerance * 6.0).into_iter().chain([points.len() - 1]) {
        let (start, end) = (fit.direction(from, corner), fit.direction(corner, from));
        fit.curve(from, corner, start, end);
        from = corner;
    }
    out
}

/// Samples where the path turns sharply, measured over a distance of `reach`.
fn corners(points: &[(P, f64)], reach: f64) -> Vec<usize> {
    let away = |i: usize, step: isize| {
        let mut j = i as isize;
        while let Some(p) = usize::try_from(j).ok().and_then(|j| points.get(j)) {
            if length(sub(p.0, points[i].0)) >= reach {
                return Some(p.0);
            }
            j += step;
        }
        None
    };
    let turn = |i: usize| {
        // Not measured near the ends, where pens often wobble.
        let (Some(before), Some(after)) = (away(i, -1), away(i, 1)) else { return 0.0 };
        let (a, b) = (sub(points[i].0, before), sub(after, points[i].0));
        (a[0] * b[1] - a[1] * b[0]).atan2(dot(a, b)).abs()
    };
    let mut out: Vec<(usize, f64)> = vec![];
    for i in 1..points.len() - 1 {
        let turn = turn(i);
        if turn < CORNER {
            continue;
        }
        // Of several samples around one corner, keep the sharpest.
        match out.last_mut() {
            Some(last) if length(sub(points[i].0, points[last.0].0)) < reach => {
                if turn > last.1 {
                    *last = (i, turn);
                }
            }
            _ => out.push((i, turn)),
        }
    }
    out.into_iter().map(|c| c.0).collect()
}

struct Fit<'a> {
    points: &'a [(P, f64)],
    tolerance: f64,
    out: &'a mut Vec<StrokePoint>,
}

impl Fit<'_> {
    /// The direction the path leaves `from` in, on the way to `to`.
    fn direction(&self, from: usize, to: usize) -> P {
        let start = self.points[from].0;
        let mut i = from;
        while i != to {
            i = if to > from { i + 1 } else { i - 1 };
            if length(sub(self.points[i].0, start)) >= 3.0 * self.tolerance {
                break;
            }
        }
        unit(sub(self.points[i].0, start))
    }

    /// Adds curves that end at each point after `from`, up to `to`.
    fn curve(&mut self, from: usize, to: usize, start: P, end: P) {
        let (first, last) = (self.points[from], self.points[to]);
        let chord = length(sub(last.0, first.0));
        if to == from + 1 {
            return self.push([first.0, add(first.0, start, chord / 3.0), add(last.0, end, chord / 3.0), last.0], last.1);
        }
        // Guess how far along the curve each sample is from the distance travelled.
        let mut at = vec![0.0];
        for i in from + 1..=to {
            at.push(at[i - from - 1] + length(sub(self.points[i].0, self.points[i - 1].0)));
        }
        let total = at[to - from];
        at.iter_mut().for_each(|t| *t /= total);

        let mut split = (from + to) / 2;
        for round in 0..5 {
            let curve = self.bezier(from, to, start, end, &at);
            let (error, worst) = self.error(from, &at, &curve, first.1, last.1);
            split = worst;
            if error <= 1.0 {
                return self.push(curve, last.1);
            }
            if error > 4.0 || round == 4 {
                break;
            }
            for (i, t) in at.iter_mut().enumerate() {
                *t = closer(&curve, self.points[from + i].0, *t);
            }
        }
        let split = split.clamp(from + 1, to - 1);
        let (before, after) = (self.direction(split, from), self.direction(split, to));
        let along = unit(sub(after, before));
        // A path that turns straight back has no single direction.
        let along = if along == [0.0; 2] { after } else { along };
        self.curve(from, split, start, [-along[0], -along[1]]);
        self.curve(split, to, along, end);
    }

    /// The curve with these end directions that is closest to the samples.
    fn bezier(&self, from: usize, to: usize, start: P, end: P, at: &[f64]) -> [P; 4] {
        let (first, last) = (self.points[from].0, self.points[to].0);
        let (mut c, mut x) = ([[0.0; 2]; 2], [0.0; 2]);
        for (i, t) in at.iter().enumerate() {
            let u = 1.0 - t;
            let b = [u * u * u, 3.0 * t * u * u, 3.0 * t * t * u, t * t * t];
            let a = [add([0.0; 2], start, b[1]), add([0.0; 2], end, b[2])];
            let ends = add(add([0.0; 2], first, b[0] + b[1]), last, b[2] + b[3]);
            let rest = sub(self.points[from + i].0, ends);
            c[0][0] += dot(a[0], a[0]);
            c[0][1] += dot(a[0], a[1]);
            c[1][1] += dot(a[1], a[1]);
            x[0] += dot(a[0], rest);
            x[1] += dot(a[1], rest);
        }
        c[1][0] = c[0][1];
        let chord = length(sub(last, first));
        let size = c[0][0] * c[1][1] - c[0][1] * c[1][0];
        let mut handles = [(x[0] * c[1][1] - x[1] * c[0][1]) / size, (c[0][0] * x[1] - c[1][0] * x[0]) / size];
        let travelled: f64 = (from..to).map(|i| length(sub(self.points[i + 1].0, self.points[i].0))).sum();
        if handles.iter().any(|h| !h.is_finite() || *h < 1e-3 * chord || *h <= 0.0 || *h > travelled) {
            handles = [chord / 3.0; 2];
        }
        [first, add(first, start, handles[0]), add(last, end, handles[1]), last]
    }

    /// The largest error, where 1 is the most allowed, and the sample it is at.
    fn error(&self, from: usize, at: &[f64], curve: &[P; 4], w0: f64, w1: f64) -> (f64, usize) {
        let mut worst = (0.0, from);
        for (i, t) in at.iter().enumerate() {
            let (p, width) = self.points[from + i];
            let distance = length(sub(p, point_at(curve, *t))) / self.tolerance;
            // The width is measured across, so half of it counts on each side.
            let width = (width - (w0 + (w1 - w0) * t)).abs() / (2.0 * self.tolerance);
            let error = distance.max(width);
            if error > worst.0 {
                worst = (error, from + i);
            }
        }
        worst
    }

    fn push(&mut self, curve: [P; 4], width: f64) {
        let relative = |a: P, b: P| sub(a, b).map(|n| n as f32);
        self.out.last_mut().expect("starts with a point").path.handle_out = relative(curve[1], curve[0]);
        let handle_in = relative(curve[2], curve[3]);
        let path = PathPoint { position: curve[3].map(|n| n as f32), handle_in, handle_out: [0.0; 2] };
        self.out.push(StrokePoint { path, width: width as f32 });
    }
}

fn point_at(c: &[P; 4], t: f64) -> P {
    let u = 1.0 - t;
    let b = [u * u * u, 3.0 * t * u * u, 3.0 * t * t * u, t * t * t];
    [0, 1].map(|k| (0..4).map(|i| b[i] * c[i][k]).sum())
}

/// One step of Newton's method towards the nearest place on the curve.
fn closer(c: &[P; 4], p: P, t: f64) -> f64 {
    let u = 1.0 - t;
    let d = sub(point_at(c, t), p);
    let first = [0, 1].map(|k| {
        3.0 * (u * u * (c[1][k] - c[0][k]) + 2.0 * u * t * (c[2][k] - c[1][k]) + t * t * (c[3][k] - c[2][k]))
    });
    let second = [0, 1].map(|k| 6.0 * (u * (c[2][k] - 2.0 * c[1][k] + c[0][k]) + t * (c[3][k] - 2.0 * c[2][k] + c[1][k])));
    let slope = dot(first, first) + dot(d, second);
    if slope > 0.0 { (t - dot(d, first) / slope).clamp(0.0, 1.0) } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(n: usize, f: impl Fn(f64) -> ([f64; 2], f64)) -> Vec<Sample> {
        let sample = |i| {
            let (p, w) = f(i as f64 / (n - 1) as f64);
            Sample { position: p.map(|n| n as f32), width: w as f32 }
        };
        (0..n).map(sample).collect()
    }

    /// The largest distance from a sample to the stroke, and the largest
    /// difference in width there.
    fn check(samples: &[Sample], stroke: &[StrokePoint]) -> (f64, f64) {
        let mut line = vec![];
        for w in stroke.windows(2) {
            let [a, b] = [w[0].path, w[1].path].map(|p| (p.position.map(f64::from), p.handle_in.map(f64::from), p.handle_out.map(f64::from)));
            let c = [a.0, add(a.0, a.2, 1.0), add(b.0, b.1, 1.0), b.0];
            let around: f64 = c.windows(2).map(|w| length(sub(w[1], w[0]))).sum();
            let steps = (around * 8.0) as i32 + 2;
            line.extend((0..=steps).map(|i| {
                let t = f64::from(i) / f64::from(steps);
                (point_at(&c, t), f64::from(w[0].width) * (1.0 - t) + f64::from(w[1].width) * t)
            }));
        }
        let mut worst = (0.0f64, 0.0f64);
        for s in samples {
            let distance = |l: &(P, f64)| length(sub(l.0, s.position.map(f64::from)));
            let near = line.iter().min_by(|a, b| distance(a).total_cmp(&distance(b))).unwrap();
            worst = (worst.0.max(distance(near)), worst.1.max((near.1 - f64::from(s.width)).abs()));
        }
        worst
    }

    #[test]
    fn smooth_strokes_need_few_points_and_stay_close() {
        let wave = samples(400, |t| ([t * 600.0, 80.0 * (t * 9.0).sin()], 2.0 + 10.0 * (t * std::f64::consts::PI).sin()));
        let spiral = samples(900, |t| ([(t * 20.0).cos() * t * 200.0, (t * 20.0).sin() * t * 200.0], 4.0));
        let line = samples(50, |t| ([t * 100.0, t * 30.0], 3.0));
        for (name, s, most) in [("wave", wave, 14), ("spiral", spiral, 30), ("line", line, 2)] {
            let stroke = fit(&s, 0.4);
            let (distance, width) = check(&s, &stroke);
            assert!(stroke.len() <= most, "{name}: {} points", stroke.len());
            assert!(distance < 0.45 && width < 1.0, "{name}: {distance} {width}");
        }
    }

    #[test]
    fn corners_stay_sharp() {
        let square = samples(401, |t| {
            let (side, along) = ((t * 4.0).floor().min(3.0), t * 4.0 - (t * 4.0).floor().min(3.0));
            let corners = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0], [0.0, 0.0]];
            let (a, b): (P, P) = (corners[side as usize], corners[side as usize + 1]);
            (add(a, sub(b, a), along), 2.0)
        });
        let stroke = fit(&square, 0.4);
        assert_eq!(stroke.len(), 5, "{stroke:?}");
        assert_eq!(stroke[1].path.position, [100.0, 0.0]);
        // There and back again.
        let back = samples(201, |t| ([100.0 * (1.0 - (2.0 * t - 1.0).abs()), 0.0], 2.0));
        assert!(check(&back, &fit(&back, 0.4)).0 < 0.45);
    }

    #[test]
    fn odd_input_gives_a_usable_stroke() {
        let s = |x: f32, y: f32, width| Sample { position: [x, y], width };
        assert_eq!(fit(&[], 0.4), []);
        let dot = fit(&[s(5.0, 5.0, 1.0), s(5.0, 5.0, 7.0), s(5.0, 5.01, 2.0)], 0.4);
        assert_eq!((dot.len(), dot[0].width), (1, 7.0));
        assert_eq!(fit(&[s(0.0, 0.0, 1.0), s(9.0, 0.0, 2.0)], 0.4).len(), 2);
        let mut seed = 1u64;
        let mut random = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 40) as f32 / (1u64 << 24) as f32
        };
        for n in [3, 10, 300] {
            let scribble: Vec<Sample> = (0..n).map(|_| s(random() * 50.0, random() * 50.0, random() * 9.0)).collect();
            let stroke = fit(&scribble, 0.4);
            assert!(stroke.iter().all(|p| p.path.handle_in.iter().chain(&p.path.handle_out).all(|n| n.is_finite())));
            assert!(check(&scribble, &stroke).0 < 0.6, "{:?}", check(&scribble, &stroke));
        }
    }
}
