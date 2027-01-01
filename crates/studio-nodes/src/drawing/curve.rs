//! Working with parts of strokes.

use studio_model::{PathPoint, StrokePoint};

pub type P = [f64; 2];

pub fn mix(a: P, b: P, t: f64) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
pub fn length(a: P, b: P) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// The distance from a point to a straight line between two others.
pub fn distance(p: P, a: P, b: P) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let size = d[0] * d[0] + d[1] * d[1];
    let t = if size > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / size).clamp(0.0, 1.0) } else { 0.0 };
    length(p, mix(a, b, t))
}

pub fn cubic(a: &StrokePoint, b: &StrokePoint) -> [P; 4] {
    let at = |p: &PathPoint, handle: [f32; 2]| [0, 1].map(|i| f64::from(p.position[i]) + f64::from(handle[i]));
    [at(&a.path, [0.0; 2]), at(&a.path, a.path.handle_out), at(&b.path, b.path.handle_in), at(&b.path, [0.0; 2])]
}

/// Splits a cubic in two.
pub fn split(c: [P; 4], t: f64) -> ([P; 4], [P; 4]) {
    let (ab, bc, cd) = (mix(c[0], c[1], t), mix(c[1], c[2], t), mix(c[2], c[3], t));
    let (abc, bcd) = (mix(ab, bc, t), mix(bc, cd, t));
    let middle = mix(abc, bcd, t);
    ([c[0], ab, abc, middle], [middle, bcd, cd, c[3]])
}

/// The points of a stroke between two places along it.
pub fn part(points: &[StrokePoint], start: f64, end: f64) -> Vec<StrokePoint> {
    let mut out: Vec<StrokePoint> = vec![];
    for (i, pair) in points.windows(2).enumerate() {
        let (from, to) = ((start - i as f64).max(0.0), (end - i as f64).min(1.0));
        if from >= to {
            continue;
        }
        if (from, to) == (0.0, 1.0) {
            // Whole segments are kept exactly as they were.
            match out.last_mut() {
                Some(p) => p.path.handle_out = pair[0].path.handle_out,
                None => out.push(StrokePoint { path: PathPoint { handle_in: [0.0; 2], ..pair[0].path }, ..pair[0] }),
            }
            out.push(StrokePoint { path: PathPoint { handle_out: [0.0; 2], ..pair[1].path }, ..pair[1] });
            continue;
        }
        let c = split(cubic(&pair[0], &pair[1]), to).0;
        let c = split(c, from / to).1;
        let relative = |p: P, to: P| [0, 1].map(|i| (p[i] - to[i]) as f32);
        let [w0, w1] = [pair[0].width, pair[1].width].map(f64::from);
        let width = |t: f64| (w0 + (w1 - w0) * t) as f32;
        let point = |p: P, handle_in, handle_out, width| StrokePoint {
            path: PathPoint { position: p.map(|n| n as f32), handle_in, handle_out },
            width,
        };
        match out.last_mut() {
            Some(p) => p.path.handle_out = relative(c[1], c[0]),
            None => out.push(point(c[0], [0.0; 2], relative(c[1], c[0]), width(from))),
        }
        out.push(point(c[3], relative(c[2], c[3]), [0.0; 2], width(to)));
    }
    out
}
