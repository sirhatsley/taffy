//! A grid over each list of shapes, so a sample tests only the curves near it.
//!
//! Each cell lists the shapes that can cover it, front to back, and for each
//! shape the curves that touch the cell. That is enough for strokes. A fill also
//! depends on curves further away, because the inside test counts every curve a
//! ray towards +x crosses. Two things account for those:
//!
//! * a number per cell, the count that is the same for the whole cell;
//! * marks on listed curves. Where a curve leaves the cell's row to the right,
//!   the count changes at the height of the point where the next, unlisted
//!   curve takes over. Joined curves share end points exactly, so the change
//!   can be worked out from the listed curve alone.
//!
//! The words of a grid, which `shapes_color` in `host.wgsl` reads:
//!
//! | Words | Contents |
//! |---|---|
//! | 2 | left and top, as floats |
//! | 1 | cells per scene unit, as a float |
//! | 2 | cells across and down |
//! | cells + 1 | where each cell's list starts, and where the last ends |
//! | the rest | lists of: shape, number of curves, count, curves |
//!
//! A listed curve is `index * 4`, plus 1 if its start is to the right and in
//! this row, plus 2 if its end is. Everything counts from the start of the grid
//! or shape, so a grid can be used in any frame without changes.

use crate::area::Area;
use crate::shape::{Curve, Kind, Shape};
use std::ops::RangeInclusive;

pub(crate) const HEADER: usize = 5;
const START_RIGHT: u32 = 1;
const END_RIGHT: u32 = 2;

type Cells = [RangeInclusive<usize>; 2];

struct Layout {
    origin: [f64; 2],
    scale: f64,
    count: [usize; 2],
    slack: f64,
}

impl Layout {
    /// Divides an area into about `cells` cells, and at most three times that.
    fn new(area: Area, cells: f64) -> Layout {
        let (min, max) = (area.min.map(f64::from), area.max.map(f64::from));
        let size = [max[0] - min[0], max[1] - min[1]];
        // Allows for rounding in the shader, which uses 32-bit floats.
        let slack = 1e-6 * min.iter().chain(&max).fold(1e-20, |a: f64, n| a.max(n.abs()));
        let cell = (size[0] * size[1] / cells).sqrt().max(size[0].max(size[1]) / cells).max(4.0 * slack);
        // Rounded now, so that the shader uses the same values.
        let origin = min.map(|n| f64::from((n - 2.0 * slack) as f32));
        let scale = f64::from((1.0 / cell) as f32);
        let count = [0, 1].map(|i| ((max[i] + 2.0 * slack - origin[i]) * scale) as usize + 1);
        Layout { origin, scale, count, slack }
    }

    /// The cells a box touches. Negative numbers become 0.
    fn cells(&self, min: [f64; 2], max: [f64; 2]) -> Cells {
        [0, 1].map(|i| {
            let cell = |n: f64| (((n - self.origin[i]) * self.scale) as usize).min(self.count[i] - 1);
            cell(min[i] - self.slack)..=cell(max[i] + self.slack)
        })
    }
    fn curve(&self, shape: &Shape, c: &Curve) -> Cells {
        let r = f64::from(shape.reach(c));
        let c = c.map(f64::from);
        self.cells([0, 1].map(|i| c[i].min(c[i + 2]).min(c[i + 4]) - r), [0, 1].map(|i| c[i].max(c[i + 2]).max(c[i + 4]) + r))
    }
    fn point(&self, x: f32, y: f32) -> Cells {
        let p = [x.into(), y.into()];
        self.cells(p, p)
    }
}

fn number(cells: &Cells) -> usize {
    cells.iter().map(|r| r.end() - r.start() + 1).product()
}

pub(crate) fn build(shapes: &[Shape], area: Area) -> Vec<u32> {
    let curves: usize = shapes.iter().map(|s| s.curves.len()).sum();
    if curves == 0 {
        return vec![0; HEADER];
    }
    // Small cells mean fewer curves in each, but wide strokes and large fills
    // then fill more of them. Use larger cells until the size is reasonable.
    let mut cells = 2.0 * curves as f64;
    let limit = 8 * curves + 1024;
    let layout = loop {
        let layout = Layout::new(area, cells);
        let mut size = 0;
        for shape in shapes {
            size += shape.curves.iter().map(|c| number(&layout.curve(shape, c))).sum::<usize>();
            if shape.kind == Kind::Fill {
                let [l, t, r, b] = shape.bounds.map(f64::from);
                size += number(&layout.cells([l, t], [r, b]));
            }
            if size > limit {
                break;
            }
        }
        if size <= limit || cells <= 1.0 {
            break layout;
        }
        cells /= 2.0;
    };

    let [across, down] = layout.count;
    let mut lists: Vec<Vec<u32>> = vec![vec![]; across * down];
    // Reused for each shape, and cleared after it.
    let mut near: Vec<Vec<u32>> = vec![vec![]; across * down];
    let mut counts = vec![0i32; across * down];
    for (index, shape) in shapes.iter().enumerate().rev() {
        let fill = shape.kind == Kind::Fill;
        for (i, c) in shape.curves.iter().enumerate() {
            let ends = [layout.point(c[0], c[1]), layout.point(c[4], c[5])];
            let [columns, rows] = layout.curve(shape, c);
            for row in rows {
                // Whether each end is above the ray, for a sample halfway down the row.
                let middle = layout.origin[1] + (row as f64 + 0.5) / layout.scale;
                let above = [c[1], c[5]].map(|y| i32::from(f64::from(y) > middle));
                if fill && *columns.start() > 0 {
                    // Counts for every cell to the left. Added up below.
                    counts[row * across + columns.start() - 1] += above[0] - above[1];
                }
                for column in columns.clone() {
                    let cell = row * across + column;
                    let right = |end: &Cells| fill && end[1].contains(&row) && *end[0].start() > column;
                    let [start, end] = ends.each_ref().map(right);
                    near[cell].push(4 * i as u32 + START_RIGHT * u32::from(start) + END_RIGHT * u32::from(end));
                }
            }
        }
        let [l, t, r, b] = shape.bounds.map(f64::from);
        let [columns, rows] = layout.cells([l, t], [r, b]);
        for row in rows {
            let mut right = 0;
            for column in columns.clone().rev() {
                let cell = row * across + column;
                right += std::mem::take(&mut counts[cell]);
                if near[cell].is_empty() && right == 0 {
                    continue;
                }
                let middle = layout.origin[1] + (row as f64 + 0.5) / layout.scale;
                let mut count = right;
                for n in &near[cell] {
                    let c = &shape.curves[*n as usize / 4];
                    let above = |y: f32| i32::from(f64::from(y) > middle);
                    if n & START_RIGHT != 0 {
                        count += above(c[1]);
                    }
                    if n & END_RIGHT != 0 {
                        count -= above(c[5]);
                    }
                }
                lists[cell].extend([index as u32, near[cell].len() as u32, count as u32]);
                lists[cell].append(&mut near[cell]);
            }
            // Cells left of the shape's own bounds always add up to nothing.
            if *columns.start() > 0 {
                counts[row * across + columns.start() - 1] = 0;
            }
        }
    }

    let mut out = vec![(layout.origin[0] as f32).to_bits(), (layout.origin[1] as f32).to_bits()];
    out.extend([(layout.scale as f32).to_bits(), across as u32, down as u32]);
    let mut at = out.len() + lists.len() + 1;
    for list in &lists {
        out.push(at as u32);
        at += list.len();
    }
    out.push(at as u32);
    out.extend(lists.into_iter().flatten());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::ShapeSet;
    use studio_model::{Color, Id, PathPoint, Stroke, StrokePoint};

    struct Random(u64);
    impl Random {
        fn next(&mut self, low: f32, high: f32) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            low + (high - low) * ((self.0 >> 40) as f32 / (1u64 << 24) as f32)
        }
        /// Often a whole number, so that corners and edges line up.
        fn coordinate(&mut self, size: f32) -> f32 {
            let n = self.next(-size, size);
            if self.next(0.0, 1.0) < 0.5 { (n / 10.0).round() * 10.0 } else { n }
        }
        fn path(&mut self, straight: bool) -> PathPoint {
            let mut p = |size| [self.coordinate(size), self.coordinate(size)];
            let position = p(200.0);
            let handles = if straight { [[0.0; 2]; 2] } else { [p(90.0), p(90.0)] };
            PathPoint { position, handle_in: handles[0], handle_out: handles[1] }
        }
    }

    const COLOR: Color = Color::Fixed { space: String::new(), rgba: [1.0; 4] };

    /// How far a ray from `p` winds because of one curve, as in the shader.
    fn crossing(c: &Curve, p: [f32; 2]) -> i32 {
        let above = c[1] > p[1];
        if above == (c[5] > p[1]) {
            return 0;
        }
        let [x0, y0, x1, y1, x2, y2] = [0, 1, 2, 3, 4, 5].map(|i| f64::from(c[i]) - f64::from(p[i % 2]));
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..60 {
            let t = (low + high) / 2.0;
            let y = (1.0 - t) * (1.0 - t) * y0 + 2.0 * t * (1.0 - t) * y1 + t * t * y2;
            if (y > 0.0) == above { low = t } else { high = t }
        }
        let t = low;
        let x = (1.0 - t) * (1.0 - t) * x0 + 2.0 * t * (1.0 - t) * x1 + t * t * x2;
        i32::from(x > 0.0) * if above { 1 } else { -1 }
    }

    /// The entries for the cell a point is in: shape, count and curves.
    fn look_up(grid: &[u32], p: [f32; 2]) -> Vec<(usize, i32, Vec<u32>)> {
        let scale = f32::from_bits(grid[2]);
        let cell = [0, 1].map(|i| ((p[i] - f32::from_bits(grid[i])) * scale).floor());
        if (0..2).any(|i| cell[i] < 0.0 || cell[i] >= grid[3 + i] as f32) {
            return vec![];
        }
        let cell = HEADER + cell[1] as usize * grid[3] as usize + cell[0] as usize;
        let (mut at, end) = (grid[cell] as usize, grid[cell + 1] as usize);
        let mut out = vec![];
        while at < end {
            let next = at + 3 + grid[at + 1] as usize;
            out.push((grid[at] as usize, grid[at + 2] as i32, grid[at + 3..next].to_vec()));
            at = next;
        }
        out
    }

    #[test]
    fn a_grid_gives_the_same_answer_as_every_curve() {
        let mut inside = 0;
        for seed in 0..300 {
            let mut r = Random(seed);
            let mut shapes = vec![];
            for _ in 0..r.next(1.0, 12.0) as u32 {
                let straight = r.next(0.0, 1.0) < 0.5;
                if r.next(0.0, 1.0) < 0.6 {
                    let contours: Vec<Vec<_>> =
                        (0..r.next(1.0, 3.0) as u32).map(|_| (0..r.next(1.0, 9.0) as u32).map(|_| r.path(straight)).collect()).collect();
                    shapes.extend(Shape::fill(&contours, &COLOR));
                } else {
                    let pencil = (r.next(0.0, 1.0) < 0.3).then(|| r.next(0.0, 9.0));
                    let most = if pencil.is_some() { 1.0 } else { 9.0 };
                    let points = (0..r.next(1.0, 9.0) as u32).map(|_| StrokePoint { path: r.path(straight), width: r.next(0.0, most) });
                    shapes.extend(Shape::stroke(&Stroke { id: Id::new("s"), color: COLOR, points: points.collect(), pencil, brush: vec![], extra: vec![] }));
                }
            }
            let set = ShapeSet::new(shapes);
            let corners: Vec<f32> = set.shapes().iter().flat_map(|s| &s.curves).flat_map(|c| [c[1], c[5]]).collect();
            for _ in 0..400 {
                let mut p = [r.coordinate(330.0), r.coordinate(330.0)];
                if !corners.is_empty() && r.next(0.0, 1.0) < 0.3 {
                    // Exactly level with the end of a curve.
                    p[1] = corners[r.next(0.0, corners.len() as f32) as usize % corners.len()];
                }
                let found = look_up(set.grid(), p);
                assert!(found.is_sorted_by(|a, b| a.0 > b.0), "front shapes come first");
                for (index, shape) in set.shapes().iter().enumerate() {
                    let entry = found.iter().find(|e| e.0 == index);
                    let near = entry.map_or(&[][..], |e| &e.2);
                    if shape.kind != Kind::Fill {
                        for (i, c) in shape.curves.iter().enumerate() {
                            let radius = shape.reach(c);
                            let within = |k: usize| {
                                let ends = [c[k], c[k + 2], c[k + 4]];
                                p[k] >= ends.iter().copied().fold(f32::MAX, f32::min) - radius
                                    && p[k] <= ends.iter().copied().fold(f32::MIN, f32::max) + radius
                            };
                            assert!(!(within(0) && within(1)) || near.contains(&(4 * i as u32)), "seed {seed}, {p:?}");
                        }
                        continue;
                    }
                    let expected: i32 = shape.curves.iter().map(|c| crossing(c, p)).sum();
                    let mut count = entry.map_or(0, |e| e.1);
                    for n in near {
                        let c = &shape.curves[*n as usize / 4];
                        count += crossing(c, p);
                        count -= i32::from(n & START_RIGHT != 0 && c[1] > p[1]);
                        count += i32::from(n & END_RIGHT != 0 && c[5] > p[1]);
                    }
                    assert_eq!(count, expected, "seed {seed}, shape {index}, {p:?}");
                    inside += u32::from(count != 0);
                }
            }
        }
        assert!(inside > 10_000, "{inside}");
    }

    #[test]
    fn grids_stay_a_reasonable_size() {
        let mut r = Random(1);
        let mut wide = |width: f32| {
            let point = |r: &mut Random| StrokePoint { path: r.path(false), width };
            let strokes = (0..200).map(|_| Stroke { id: Id::new("s"), color: COLOR, points: vec![point(&mut r), point(&mut r)], pencil: None, brush: vec![], extra: vec![] });
            ShapeSet::new(strokes.filter_map(|s| Shape::stroke(&s)).collect())
        };
        for set in [wide(1.0), wide(300.0)] {
            let curves: usize = set.shapes().iter().map(|s| s.curves.len()).sum();
            assert!(set.grid().len() < 50 * curves + 5000, "{} words for {curves} curves", set.grid().len());
        }
        // A flat line and a dot have no height.
        for x in [0.0, 1e6] {
            let point = |x| StrokePoint { path: PathPoint { position: [x, 5.0], ..Default::default() }, width: 0.0 };
            let line = Stroke { id: Id::new("s"), color: COLOR, points: vec![point(0.0), point(x)], pencil: None, brush: vec![], extra: vec![] };
            let set = ShapeSet::new(Shape::stroke(&line).into_iter().collect());
            assert_eq!(look_up(set.grid(), [x / 2.0, 5.0]).len(), 1);
        }
    }
}
