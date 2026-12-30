//! Converts editable curves into the forms the GPU samples.
//!
//! All kinds are lists of quadratic Béziers:
//! * fills are split so each curve only rises or only falls, which makes the
//!   inside test exact at the joins between curves;
//! * strokes keep their centerline, with a radius at each end. A stroke is the
//!   area covered by a round brush that changes size along the way;
//! * pencil strokes are the same, but have one radius for the whole stroke, and
//!   an opacity at each end instead;
//! * strokes with a brush have more data than that. See `ink.rs`.

use crate::area::Area;
use studio_model::{Art, Color, PathPoint, Stroke};

/// How far a converted curve may stray from the original, in scene units.
const TOLERANCE: f64 = 0.005;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fill = 0,
    Stroke = 1,
    Pencil = 2,
    Brush = 3,
}

/// `[x0, y0, x1, y1, x2, y2, start radius, end radius]`, or opacities for a
/// pencil stroke.
pub type Curve = [f32; 8];

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub kind: Kind,
    pub color: Color,
    /// Half the width of a pencil stroke, and else 0.
    pub radius: f32,
    /// `[left, top, right, bottom]`
    pub bounds: [f32; 4],
    pub curves: Vec<Curve>,
    /// What a brush needs besides. It comes after the curves on the GPU.
    pub extra: Vec<Curve>,
}

/// Shapes in painting order: later ones cover earlier ones.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeSet {
    shapes: Vec<Shape>,
    area: Area,
    grid: Vec<u32>,
}

impl Default for ShapeSet {
    fn default() -> ShapeSet {
        ShapeSet::new(vec![])
    }
}

impl ShapeSet {
    pub fn new(shapes: Vec<Shape>) -> ShapeSet {
        let area = shapes.iter().fold(Area::EMPTY, |all, shape| {
            let [left, top, right, bottom] = shape.bounds;
            all.union(Area { min: [left, top], max: [right, bottom] })
        });
        ShapeSet { grid: crate::grid::build(&shapes, area), area, shapes }
    }
    pub fn shapes(&self) -> &[Shape] {
        &self.shapes
    }
    /// The area that contains every shape.
    pub fn area(&self) -> Area {
        self.area
    }
    /// With everything else that shapes have in the same buffer.
    pub(crate) fn curve_count(&self) -> usize {
        self.shapes.iter().map(Shape::rows).sum()
    }
    /// Which curves are where. The format is described in `grid.rs`.
    pub(crate) fn grid(&self) -> &[u32] {
        &self.grid
    }
    pub fn strokes(art: &Art) -> ShapeSet {
        ShapeSet::new(art.strokes.iter().filter_map(Shape::line).collect())
    }
    pub fn sketches(art: &Art) -> ShapeSet {
        ShapeSet::new(art.sketches.iter().filter_map(Shape::stroke).collect())
    }
    pub fn fills(art: &Art) -> ShapeSet {
        ShapeSet::new(art.fills.iter().filter_map(|f| Shape::fill(&f.contours, &f.color)).collect())
    }
}

type P = [f64; 2];

fn point(p: [f32; 2]) -> P {
    [p[0].into(), p[1].into()]
}
fn mix(a: P, b: P, t: f64) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

/// The nib of a round brush.
const ROUND: [f64; 3] = [1.0, 0.0, 1.0];

/// The four control points between two path points.
pub(crate) fn cubic(a: &PathPoint, b: &PathPoint) -> [P; 4] {
    let (start, end) = (point(a.position), point(b.position));
    let (out, back) = (point(a.handle_out), point(b.handle_in));
    [start, [start[0] + out[0], start[1] + out[1]], [end[0] + back[0], end[1] + back[1]], end]
}

fn at(c: &[P; 4], t: f64) -> P {
    let (ab, bc, cd) = (mix(c[0], c[1], t), mix(c[1], c[2], t), mix(c[2], c[3], t));
    mix(mix(ab, bc, t), mix(bc, cd, t), t)
}

/// The control points of the part of a cubic between two parameters.
fn part(c: &[P; 4], from: f64, to: f64) -> [P; 4] {
    let blossom = |a, b, d| {
        let (x, y, z) = (mix(c[0], c[1], a), mix(c[1], c[2], a), mix(c[2], c[3], a));
        mix(mix(x, y, b), mix(y, z, b), d)
    };
    [blossom(from, from, from), blossom(from, from, to), blossom(from, to, to), blossom(to, to, to)]
}

fn angle(a: P, b: P) -> f64 {
    (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1]).abs()
}

/// How many quadratics are needed for the tolerance, and so that no single one
/// turns far, which keeps the closest-point search on the GPU reliable. A flat
/// nib stretches everything by `nib` for that search, which makes turns sharper.
fn pieces(c: &[P; 4], nib: [f64; 3]) -> usize {
    let third = [0, 1].map(|i| c[3][i] - 3.0 * c[2][i] + 3.0 * c[1][i] - c[0][i]);
    let error = third[0].hypot(third[1]) * 3f64.sqrt() / 36.0;
    let seen = |v: P| [nib[0] * v[0] + nib[1] * v[1], nib[1] * v[0] + nib[2] * v[1]];
    let (a, b, d) = (seen(sub(c[1], c[0])), seen(sub(c[2], c[1])), seen(sub(c[3], c[2])));
    let turn = (angle(a, b) + angle(b, d)) / 0.6;
    (error / TOLERANCE).cbrt().max(turn).ceil().clamp(1.0, 64.0) as usize
}

/// Calls `f` with each quadratic and the cubic parameters it spans.
pub(crate) fn quadratics(c: &[P; 4], nib: [f64; 3], mut f: impl FnMut([P; 3], f64, f64)) {
    let n = pieces(c, nib);
    let mut start = c[0];
    for i in 0..n {
        let (from, to) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
        let q = part(c, from, to);
        let middle = [0, 1].map(|k| (3.0 * (q[1][k] + q[2][k]) - q[0][k] - q[3][k]) / 4.0);
        // Neighbours must share exactly the same end points.
        let end = if i + 1 == n { c[3] } else { at(c, to) };
        f([start, middle, end], from, to);
        start = end;
    }
}

fn bounds(curves: &[Curve], reach: impl Fn(&Curve) -> f32) -> [f32; 4] {
    let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for c in curves {
        let r = reach(c);
        for p in [[c[0], c[1]], [c[2], c[3]], [c[4], c[5]]] {
            b = [b[0].min(p[0] - r), b[1].min(p[1] - r), b[2].max(p[0] + r), b[3].max(p[1] + r)];
        }
    }
    b
}

impl Kind {
    /// How far a shape goes from one of its curves.
    fn reach(self, c: &Curve, radius: f32) -> f32 {
        if self == Kind::Pencil { radius } else { c[6].max(c[7]) }
    }
}

impl Shape {
    pub(crate) fn reach(&self, c: &Curve) -> f32 {
        self.kind.reach(c, self.radius)
    }

    /// How many rows it has in the buffer of curves.
    pub(crate) fn rows(&self) -> usize {
        self.curves.len() + self.extra.len()
    }

    /// The shape for `strokes_color` in the shader, which has no pencils. A pencil
    /// stroke is drawn with a brush instead, and looks the same.
    pub fn line(stroke: &Stroke) -> Option<Shape> {
        if stroke.pencil.is_none() || !stroke.brush.is_empty() {
            return Shape::stroke(stroke);
        }
        let brush = vec![("seed".into(), studio_model::json::Value::int(0))];
        Shape::stroke(&Stroke { brush, ..stroke.clone() })
    }
    /// Returns `None` if there is nothing to draw.
    pub fn stroke(stroke: &Stroke) -> Option<Shape> {
        if !stroke.brush.is_empty() {
            return crate::ink::shape(stroke);
        }
        let (kind, half) = if stroke.pencil.is_some() { (Kind::Pencil, 1.0) } else { (Kind::Stroke, 0.5) };
        let mut curves = vec![];
        let mut add = |q: [P; 3], r: [f64; 2]| {
            curves.push([q[0][0], q[0][1], q[1][0], q[1][1], q[2][0], q[2][1], r[0], r[1]].map(|n| n as f32));
        };
        if let [dot] = &stroke.points[..] {
            add([point(dot.path.position); 3], [f64::from(dot.width) * half; 2]);
        }
        for pair in stroke.points.windows(2) {
            let [a, b] = [pair[0].width, pair[1].width].map(|w| f64::from(w) * half);
            quadratics(&cubic(&pair[0].path, &pair[1].path), ROUND, |q, from, to| {
                add(q, [from, to].map(|t| a + (b - a) * t));
            });
        }
        Shape::with(kind, &stroke.color, stroke.pencil.unwrap_or(0.0) / 2.0, curves, vec![])
    }

    /// Returns `None` if there is nothing to draw.
    pub fn fill(contours: &[Vec<PathPoint>], color: &Color) -> Option<Shape> {
        let mut curves = vec![];
        let mut add = |q: [P; 3]| {
            let [x0, y0, x1, y1, x2, y2] = [q[0][0], q[0][1], q[1][0], q[1][1], q[2][0], q[2][1]].map(|n| n as f32);
            // Level curves are kept, because grids need contours without gaps.
            if [x0, y0] != [x2, y2] {
                curves.push([x0, y0, x1, y1.clamp(y0.min(y2), y0.max(y2)), x2, y2, 0.0, 0.0]);
            }
        };
        for contour in contours {
            for (i, a) in contour.iter().enumerate() {
                let b = &contour[(i + 1) % contour.len()];
                quadratics(&cubic(a, b), ROUND, |q, _, _| {
                    let (rise, fall) = (q[1][1] - q[0][1], q[1][1] - q[2][1]);
                    if rise * fall > 0.0 {
                        // Split at the highest or lowest point.
                        let t = rise / (rise + fall);
                        let (ab, bc) = (mix(q[0], q[1], t), mix(q[1], q[2], t));
                        let top = mix(ab, bc, t);
                        add([q[0], [ab[0], top[1]], top]);
                        add([top, [bc[0], top[1]], q[2]]);
                    } else {
                        add(q);
                    }
                });
            }
        }
        Shape::with(Kind::Fill, color, 0.0, curves, vec![])
    }

    pub(crate) fn with(kind: Kind, color: &Color, radius: f32, curves: Vec<Curve>, extra: Vec<Curve>) -> Option<Shape> {
        let bounds = bounds(&curves, |c| kind.reach(c, radius));
        // Extreme coordinates can overflow. Those shapes are far outside any view.
        let ok = !curves.is_empty() && curves.iter().chain(&extra).flatten().chain(&bounds).all(|n| n.is_finite());
        ok.then(|| Shape { kind, color: color.clone(), radius, bounds, curves, extra })
    }
}
