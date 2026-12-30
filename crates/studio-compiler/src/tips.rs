//! The shapes that a brush can stamp along a line. They are Bézier curves like
//! everything else, so a stamp is as sharp as a fill at any size.

use crate::shape::{Curve, Shape};
use std::sync::LazyLock;
use studio_model::{Color, PathPoint};

/// What the user sees, and what is saved. The first one isn't a stamp: the brush
/// covers the whole line. The second one is round, and needs no curves.
pub const TIPS: [&str; 24] = [
    "Line", "Dot", "Square", "Dash", "Triangle", "Diamond", "Star", "Spark", "Heart", "Leaf", "Grass", "Flower", "Drop", "Splat", "Rock", "Cloud",
    "Snowflake", "Ring", "Moon", "Chevron", "Cross", "Strand", "Feather", "Scale",
];
pub const LINE: usize = 0;
pub const DOT: usize = 1;

/// A corner, or a place that the shape goes through smoothly.
enum At {
    Corner(f32, f32),
    Round(f32, f32),
}
use At::{Corner, Round};

impl At {
    fn place(&self) -> [f32; 2] {
        match *self {
            Corner(x, y) | Round(x, y) => [x, y],
        }
    }
}

/// A closed path. It leaves round places in the direction from the one before to
/// the one after.
fn path(all: &[At]) -> Vec<PathPoint> {
    let count = all.len();
    let point = |i: usize| {
        let (before, position, after) = (all[(i + count - 1) % count].place(), all[i].place(), all[(i + 1) % count].place());
        if let Corner(..) = all[i] {
            // Handles at a third of the way make straight lines that are even.
            let third = |to: [f32; 2]| [(to[0] - position[0]) / 3.0, (to[1] - position[1]) / 3.0];
            return PathPoint { position, handle_in: third(before), handle_out: third(after) };
        }
        let along = [after[0] - before[0], after[1] - before[1]];
        let whole = along[0].hypot(along[1]).max(1e-6);
        let handle = |to: [f32; 2]| (to[0] - position[0]).hypot(to[1] - position[1]) / 3.0 / whole * 1.15;
        let (back, out) = (handle(before), handle(after));
        PathPoint { position, handle_in: along.map(|n| -n * back), handle_out: along.map(|n| n * out) }
    };
    (0..count).map(point).collect()
}

/// A place at an angle in turns, and a distance from the middle.
fn polar(turn: f32, away: f32) -> [f32; 2] {
    let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
    [away * cos, away * sin]
}
fn corner([x, y]: [f32; 2]) -> At {
    Corner(x, y)
}
fn round([x, y]: [f32; 2]) -> At {
    Round(x, y)
}

fn star(points: usize, inner: f32) -> Vec<PathPoint> {
    let all: Vec<At> = (0..2 * points).map(|i| corner(polar(i as f32 / (2 * points) as f32 - 0.25, if i % 2 == 0 { 1.0 } else { inner }))).collect();
    path(&all)
}
fn circle(radius: f32, reverse: bool) -> Vec<PathPoint> {
    let all: Vec<At> = (0..8).map(|i| round(polar(if reverse { -i as f32 } else { i as f32 } / 8.0, radius))).collect();
    path(&all)
}
fn moved(mut path: Vec<PathPoint>, by: [f32; 2]) -> Vec<PathPoint> {
    path.iter_mut().for_each(|p| p.position = [p.position[0] + by[0], p.position[1] + by[1]]);
    path
}
/// Goes around at distances that are given for even steps.
fn blob(away: &[f32], smooth: bool) -> Vec<PathPoint> {
    let at = |(i, r): (usize, &f32)| polar(i as f32 / away.len() as f32, *r);
    path(&away.iter().enumerate().map(|p| if smooth { round(at(p)) } else { corner(at(p)) }).collect::<Vec<_>>())
}

/// Stamps that have a direction point to the right, along the line.
fn contours(tip: usize) -> Vec<Vec<PathPoint>> {
    match TIPS[tip] {
        "Square" => vec![path(&[Corner(-1.0, -1.0), Corner(1.0, -1.0), Corner(1.0, 1.0), Corner(-1.0, 1.0)])],
        "Dash" => vec![path(&[Corner(-1.0, -0.24), Corner(1.0, -0.24), Corner(1.0, 0.24), Corner(-1.0, 0.24)])],
        "Triangle" => vec![path(&[Corner(1.0, 0.0), Corner(-0.6, 0.85), Corner(-0.6, -0.85)])],
        "Diamond" => vec![path(&[Corner(1.0, 0.0), Corner(0.0, 0.7), Corner(-1.0, 0.0), Corner(0.0, -0.7)])],
        "Star" => vec![star(5, 0.42)],
        "Spark" => {
            let near = |x: f32, y: f32| Round(x * 0.16, y * 0.16);
            vec![path(&[Corner(1.0, 0.0), near(1.0, 1.0), Corner(0.0, 1.0), near(-1.0, 1.0), Corner(-1.0, 0.0), near(-1.0, -1.0), Corner(0.0, -1.0), near(1.0, -1.0)])]
        }
        "Heart" => vec![path(&[
            Corner(0.0, -0.42), Round(0.28, -0.78), Round(0.66, -0.8), Round(0.92, -0.42), Round(0.78, 0.06), Corner(0.0, 0.92),
            Round(-0.78, 0.06), Round(-0.92, -0.42), Round(-0.66, -0.8), Round(-0.28, -0.78),
        ])],
        "Leaf" => vec![path(&[Corner(1.0, 0.0), Round(0.25, 0.4), Round(-0.4, 0.36), Corner(-0.8, 0.05), Corner(-1.0, 0.04), Corner(-1.0, -0.04), Corner(-0.8, -0.05), Round(-0.4, -0.36), Round(0.25, -0.4)])],
        "Grass" => vec![path(&[Corner(-1.0, -0.12), Round(-0.3, -0.2), Round(0.4, -0.12), Corner(1.0, 0.28), Round(0.4, 0.08), Round(-0.3, 0.06), Corner(-1.0, 0.12)])],
        "Flower" => {
            let petal = |i: usize| {
                let turn = i as f32 / 5.0 - 0.25;
                let at = |t: f32, r: f32| polar(turn + t, r);
                path(&[corner(at(0.0, 0.16)), round(at(0.075, 0.6)), round(at(0.055, 0.92)), round(at(0.0, 0.98)), round(at(-0.055, 0.92)), round(at(-0.075, 0.6))].into_iter().rev().collect::<Vec<_>>())
            };
            (0..5).map(petal).collect()
        }
        "Drop" => vec![path(&[Corner(1.0, 0.0), Round(0.1, 0.34), Round(-0.5, 0.48), Round(-0.97, 0.0), Round(-0.5, -0.48), Round(0.1, -0.34)])],
        "Splat" => {
            let dot = |turn: f32, away: f32, radius: f32| moved(circle(radius, false), polar(turn, away));
            // Runs that end in a drop, around a blot.
            let runs = [(0.0, 0.62, 0.2), (0.13, 0.5, 0.17), (0.27, 0.66, 0.15), (0.41, 0.52, 0.22), (0.56, 0.7, 0.13), (0.68, 0.5, 0.18), (0.83, 0.6, 0.16)];
            let drops = [(0.2, 0.9, 0.08), (0.47, 0.88, 0.06), (0.6, 0.94, 0.05), (0.92, 0.86, 0.09)];
            let neck = |(turn, away, radius): (f32, f32, f32)| {
                let at = |t: f32, r: f32| round(polar(turn + t, r));
                path(&[at(-0.09, 0.3), at(-radius * 0.09, away), at(radius * 0.09, away), at(0.09, 0.3)])
            };
            let all = runs.into_iter().flat_map(|r| [neck(r), dot(r.0, r.1, r.2 * 0.75)]);
            all.chain(drops.map(|(t, a, r)| dot(t, a, r))).chain([circle(0.42, false)]).collect()
        }
        "Rock" => vec![blob(&[0.95, 0.8, 0.98, 0.72, 0.9, 0.7, 1.0], false)],
        "Cloud" => {
            let puff = |i: usize| moved(circle([0.42, 0.36, 0.44, 0.34, 0.4, 0.37, 0.43][i], false), polar(i as f32 / 7.0, 0.56));
            (0..7).map(puff).chain([circle(0.5, false)]).collect()
        }
        "Snowflake" => {
            // Arms and their branches overlap in the middle, where all of them
            // go around the same way.
            let bar = |from: [f32; 2], to: [f32; 2], half: f32| {
                let d = [to[0] - from[0], to[1] - from[1]];
                let long = d[0].hypot(d[1]);
                let n = [-d[1] / long * half, d[0] / long * half];
                path(&[Corner(from[0] - n[0], from[1] - n[1]), Corner(to[0] - n[0], to[1] - n[1]), Corner(to[0] + n[0], to[1] + n[1]), Corner(from[0] + n[0], from[1] + n[1])])
            };
            (0..6).flat_map(|i| {
                let turn = i as f32 / 6.0;
                let start = polar(turn, 0.55);
                let side = |by: f32| {
                    let d = polar(turn + by, 0.34);
                    bar(start, [start[0] + d[0], start[1] + d[1]], 0.055)
                };
                [bar([0.0; 2], polar(turn, 0.99), 0.07), side(0.13), side(-0.13)]
            }).collect()
        }
        "Ring" => vec![circle(1.0, false), circle(0.72, true)],
        "Moon" => vec![path(&[Corner(0.35, -0.93), Round(-0.55, -0.8), Round(-1.0, 0.0), Round(-0.55, 0.8), Corner(0.35, 0.93), Round(-0.2, 0.52), Round(-0.42, 0.0), Round(-0.2, -0.52)])],
        "Chevron" => vec![path(&[Corner(-0.65, -0.75), Corner(-0.1, -0.75), Corner(0.75, 0.0), Corner(-0.1, 0.75), Corner(-0.65, 0.75), Corner(0.2, 0.0)])],
        "Cross" => {
            let (a, b) = (0.28, 0.95);
            let all = [[a, -b], [a, -a], [b, -a], [b, a], [a, a], [a, b], [-a, b], [-a, a], [-b, a], [-b, -a], [-a, -a], [-a, -b]];
            vec![path(&all.map(corner))]
        }
        // One turn of a rope or a braid.
        "Strand" => vec![path(&[Corner(-1.0, 0.5), Round(-0.55, -0.08), Round(0.1, -0.34), Corner(1.0, -0.5), Round(0.55, 0.08), Round(-0.1, 0.34)])],
        "Feather" => {
            let barb = |x: f32, side: f32| path(&if side > 0.0 {
                [Corner(x, 0.0), Corner(x + 0.13, 0.0), Round(x + 0.02, 0.28), Corner(x - 0.22, 0.42), Round(x - 0.08, 0.2)]
            } else {
                [Corner(x, 0.0), Round(x - 0.08, -0.2), Corner(x - 0.22, -0.42), Round(x + 0.02, -0.28), Corner(x + 0.13, 0.0)]
            });
            let shaft = path(&[Corner(-1.0, -0.035), Corner(0.98, -0.01), Corner(0.98, 0.01), Corner(-1.0, 0.035)]);
            (0..7).flat_map(|i| [barb(i as f32 * 0.21 - 0.5, 1.0), barb(i as f32 * 0.21 - 0.5, -1.0)]).chain([shaft]).collect()
        }
        "Scale" => vec![path(&[Corner(-0.5, -0.85), Round(0.35, -0.78), Round(0.85, 0.0), Round(0.35, 0.78), Corner(-0.5, 0.85), Round(-0.15, 0.0)])],
        _ => vec![],
    }
}

static CURVES: LazyLock<Vec<Vec<Curve>>> = LazyLock::new(|| {
    let color = Color::Fixed { space: String::new(), rgba: [0.0; 4] };
    let one = |tip: usize| {
        let mut all = contours(tip);
        // The furthest point is at a distance of 1.
        let far = all.iter().flatten().map(|p| p.position[0].hypot(p.position[1])).fold(1e-6, f32::max);
        for n in all.iter_mut().flatten().flat_map(|p| [&mut p.position, &mut p.handle_in, &mut p.handle_out]) {
            *n = n.map(|n| n / far);
        }
        Shape::fill(&all, &color).map_or(vec![], |s| s.curves)
    };
    (0..TIPS.len()).map(one).collect()
});

/// The curves of a stamp, which fits into a circle with a radius of 1. Each only
/// rises or falls, like those of a fill. None for the first two.
pub fn curves(tip: usize) -> &'static [Curve] {
    CURVES.get(tip).map_or(&[], |c| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stamp_has_a_shape_that_fits() {
        for (tip, name) in TIPS.iter().enumerate().skip(DOT + 1) {
            let all = curves(tip);
            assert!((3..200).contains(&all.len()), "{name}: {}", all.len());
            let far = all.iter().flat_map(|c| [[c[0], c[1]], [c[4], c[5]]]).map(|p| p[0].hypot(p[1])).fold(0.0, f32::max);
            assert!((0.95..1.12).contains(&far), "{name}: {far}");
        }
        assert!(curves(LINE).is_empty() && curves(DOT).is_empty());
    }
}
