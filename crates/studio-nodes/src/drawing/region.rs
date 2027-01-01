//! Finds the closed area around a point, for the fill tool.
//!
//! The boundary lines are divided where they cross, which makes a graph of
//! curves and the points where they meet. Going round the graph, always taking
//! the next turn, gives the outline of each area. Crossings are found on fine
//! straight pieces of the curves, but the outlines are made of the curves
//! themselves, so neighbouring fills share their edges.

use super::curve::{P, cubic, distance, length, mix, part, split};
use std::collections::{BinaryHeap, HashMap};
use studio_model::{PathPoint, Stroke, StrokePoint};

/// How far the straight pieces may be from the curves.
const FINE: f64 = 0.02;
/// Points closer than this are the same point.
const SAME: f64 = 1e-3;
/// A gap is only closed if the way round is this many times longer. Otherwise
/// a line's loose end next to a crossing would cut off a sliver.
const ROUND: f64 = 6.0;

struct Line {
    points: Vec<StrokePoint>,
    /// Positions, and how far along the line each is: the segment, plus the
    /// part of it.
    pieces: Vec<(P, f64)>,
}

impl Line {
    fn new(points: Vec<StrokePoint>) -> Line {
        let mut pieces = vec![];
        for (i, pair) in points.windows(2).enumerate() {
            let c = cubic(&pair[0], &pair[1]);
            let bend = |a: P, b: P, c: P| (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1]);
            let bend = bend(c[0], c[1], c[2]).max(bend(c[1], c[2], c[3]));
            let steps = (0.75 * bend / FINE).sqrt().ceil().clamp(1.0, 500.0) as usize;
            for step in usize::from(i > 0)..=steps {
                let t = step as f64 / steps as f64;
                pieces.push((split(c, t).0[3], i as f64 + t));
            }
        }
        Line { points, pieces }
    }

    /// The length of the line up to each piece.
    fn lengths(&self) -> Vec<f64> {
        let mut total = 0.0;
        let steps = self.pieces.windows(2).map(|w| length(w[0].0, w[1].0));
        [0.0].into_iter().chain(steps).map(|n| { total += n; total }).collect()
    }

    /// The length up to a place on the line.
    fn travelled(&self, lengths: &[f64], along: f64) -> f64 {
        let i = self.pieces.partition_point(|p| p.1 <= along).clamp(1, self.pieces.len() - 1);
        let (a, b) = (self.pieces[i - 1].1, self.pieces[i].1);
        lengths[i - 1] + (lengths[i] - lengths[i - 1]) * ((along - a) / (b - a)).clamp(0.0, 1.0)
    }

    /// Half the width of the stroke that the line came from.
    fn half(&self, along: f64) -> f64 {
        let i = (along as usize).min(self.points.len() - 2);
        let [a, b] = [i, i + 1].map(|i| f64::from(self.points[i].width) / 2.0);
        a + (b - a) * (along - i as f64)
    }
}

/// Finds pieces of lines by position.
struct Finder {
    cell: f64,
    cells: HashMap<[i64; 2], Vec<(usize, usize)>>,
}

impl Finder {
    fn new(lines: &[Line]) -> Finder {
        let (mut total, mut count) = (0.0, 0.0);
        for pair in lines.iter().flat_map(|l| l.pieces.windows(2)) {
            total += length(pair[0].0, pair[1].0);
            count += 1.0;
        }
        // Lines are mostly made of pieces of similar length.
        let cell = f64::max(2.0 * total / f64::max(count, 1.0), 0.5);
        let mut finder = Finder { cell, cells: HashMap::new() };
        for (i, line) in lines.iter().enumerate() {
            for (j, pair) in line.pieces.windows(2).enumerate() {
                for key in finder.around(pair[0].0, pair[1].0, SAME) {
                    finder.cells.entry(key).or_default().push((i, j));
                }
            }
        }
        finder
    }

    /// The cells near a straight piece.
    fn around(&self, a: P, b: P, reach: f64) -> impl Iterator<Item = [i64; 2]> + use<> {
        let cell = |n: f64| (n / self.cell).floor() as i64;
        let [x, y] = [0, 1].map(|i| cell(a[i].min(b[i]) - reach)..=cell(a[i].max(b[i]) + reach));
        x.flat_map(move |x| y.clone().map(move |y| [x, y]))
    }

    /// The pieces that may be within `reach` of a point, each once.
    fn near(&self, p: P, reach: f64) -> Vec<(usize, usize)> {
        let mut out: Vec<_> = self.around(p, p, reach).filter_map(|key| self.cells.get(&key)).flatten().copied().collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

struct Edge {
    line: usize,
    /// Where on the line it starts and ends.
    from: f64,
    to: f64,
    ends: [usize; 2],
    pieces: Vec<P>,
    length: f64,
}

/// Lines divided where they meet.
struct Graph {
    points: Vec<P>,
    edges: Vec<Edge>,
}

/// Points where lines meet, without duplicates.
#[derive(Default)]
struct Points {
    all: Vec<P>,
    cells: HashMap<[i64; 2], Vec<usize>>,
}

impl Points {
    fn add(&mut self, p: P) -> usize {
        let [x, y] = p.map(|n| (n / SAME).floor() as i64);
        for key in (-1..=1).flat_map(|i| (-1..=1).map(move |j| [x + i, y + j])) {
            let found = self.cells.get(&key).into_iter().flatten().find(|i| length(self.all[**i], p) <= SAME);
            if let Some(i) = found {
                return *i;
            }
        }
        self.all.push(p);
        self.cells.entry([x, y]).or_default().push(self.all.len() - 1);
        self.all.len() - 1
    }
}

/// Where two straight pieces cross, as a part of each.
fn crossing(a: [P; 2], b: [P; 2]) -> Option<(f64, f64)> {
    let (u, v) = ([a[1][0] - a[0][0], a[1][1] - a[0][1]], [b[1][0] - b[0][0], b[1][1] - b[0][1]]);
    let w = [b[0][0] - a[0][0], b[0][1] - a[0][1]];
    let cross = |a: P, b: P| a[0] * b[1] - a[1] * b[0];
    let size = cross(u, v);
    let (s, t) = (cross(w, v) / size, cross(w, u) / size);
    // Parallel pieces give infinity or NaN, which aren't in the range.
    ((0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t)).then_some((s, t))
}

fn divide(lines: &[Line], finder: &Finder) -> Graph {
    let mut points = Points::default();
    let mut cuts: Vec<Vec<(f64, usize)>> = vec![];
    for line in lines {
        let (first, last) = (line.pieces[0], *line.pieces.last().expect("lines have two points"));
        cuts.push(vec![(first.1, points.add(first.0)), (last.1, points.add(last.0))]);
    }
    let piece = |(i, j): (usize, usize)| [lines[i].pieces[j], lines[i].pieces[j + 1]];
    for cell in finder.cells.values() {
        for (n, a) in cell.iter().enumerate() {
            for b in &cell[n + 1..] {
                if a.0 == b.0 && a.1.abs_diff(b.1) <= 1 {
                    continue;
                }
                let (pa, pb) = (piece(*a), piece(*b));
                if let Some((s, t)) = crossing([pa[0].0, pa[1].0], [pb[0].0, pb[1].0]) {
                    let point = points.add(mix(pa[0].0, pa[1].0, s));
                    cuts[a.0].push((pa[0].1 + (pa[1].1 - pa[0].1) * s, point));
                    cuts[b.0].push((pb[0].1 + (pb[1].1 - pb[0].1) * t, point));
                }
            }
        }
    }
    // Ends that only just touch another line.
    for (i, line) in lines.iter().enumerate() {
        for (j, end) in [(0, line.pieces[0]), (line.pieces.len() - 2, line.pieces[line.pieces.len() - 1])] {
            for other in finder.near(end.0, SAME) {
                let [a, b] = piece(other);
                if (other.0 == i && other.1.abs_diff(j) <= 1) || distance(end.0, a.0, b.0) > SAME {
                    continue;
                }
                let t = length(a.0, end.0) / length(a.0, b.0).max(f64::MIN_POSITIVE);
                cuts[other.0].push((a.1 + (b.1 - a.1) * t.min(1.0), points.add(end.0)));
            }
        }
    }

    let mut edges = vec![];
    for (i, mut cuts) in cuts.into_iter().enumerate() {
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        for pair in cuts.windows(2) {
            let ((from, a), (to, b)) = (pair[0], pair[1]);
            let inside = lines[i].pieces.iter().filter(|p| p.1 > from && p.1 < to).map(|p| p.0);
            let mut pieces = vec![points.all[a]];
            for p in inside.chain([points.all[b]]) {
                if length(p, pieces[pieces.len() - 1]) > 0.0 {
                    pieces.push(p);
                }
            }
            let long = pieces.windows(2).map(|w| length(w[0], w[1])).sum();
            // The same crossing found twice leaves nothing in between.
            if a == b && long < 4.0 * SAME || pieces.len() < 2 {
                continue;
            }
            edges.push(Edge { line: i, from, to, ends: [a, b], pieces, length: long });
        }
    }
    Graph { points: points.all, edges }
}

/// One side of an edge: twice the edge's index, plus 1 when going backwards.
type Side = usize;

impl Graph {
    /// The outlines of every area, as sides in order.
    fn outlines(&self) -> Vec<Vec<Side>> {
        let mut leaving: Vec<Vec<(f64, Side)>> = vec![vec![]; self.points.len()];
        for (i, e) in self.edges.iter().enumerate() {
            let n = e.pieces.len();
            for (side, a, b) in [(2 * i, e.pieces[0], e.pieces[1]), (2 * i + 1, e.pieces[n - 1], e.pieces[n - 2])] {
                leaving[e.ends[side % 2]].push(((b[1] - a[1]).atan2(b[0] - a[0]), side));
            }
        }
        let mut next = vec![0; 2 * self.edges.len()];
        for around in &mut leaving {
            around.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (i, (_, side)) in around.iter().enumerate() {
                // Arriving along a side means leaving by the one before its other half.
                next[side ^ 1] = around[(i + around.len() - 1) % around.len()].1;
            }
        }
        let mut done = vec![false; next.len()];
        let mut out = vec![];
        for first in 0..next.len() {
            let mut outline = vec![];
            let mut side = first;
            while !done[side] {
                done[side] = true;
                outline.push(side);
                side = next[side];
            }
            if !outline.is_empty() {
                out.push(outline);
            }
        }
        out
    }

    /// Removes edges that have the same area on both sides, such as loose ends.
    fn trim(&mut self) {
        let mut area = vec![0; 2 * self.edges.len()];
        for (i, outline) in self.outlines().into_iter().enumerate() {
            outline.into_iter().for_each(|side| area[side] = i);
        }
        let mut i = 0;
        self.edges.retain(|_| {
            i += 2;
            area[i - 2] != area[i - 1]
        });
    }

    fn pieces(&self, outline: &[Side]) -> Vec<P> {
        let mut out = vec![];
        for side in outline {
            let pieces = &self.edges[side / 2].pieces;
            if side % 2 == 0 {
                out.extend(&pieces[1..]);
            } else {
                out.extend(pieces[..pieces.len() - 1].iter().rev());
            }
        }
        out
    }

    /// The distances along lines from a point to others, up to a limit.
    fn walk(&self, from: usize, limit: f64, joined: &[Vec<usize>]) -> HashMap<usize, f64> {
        let mut best = HashMap::from([(from, 0.0)]);
        let mut queue = BinaryHeap::from([(std::cmp::Reverse(0u64), from)]);
        while let Some((std::cmp::Reverse(key), at)) = queue.pop() {
            let so_far = f64::from_bits(key);
            if so_far > best[&at] {
                continue;
            }
            for e in &joined[at] {
                let e = &self.edges[*e];
                let to = if e.ends[0] == at { e.ends[1] } else { e.ends[0] };
                let long = so_far + e.length;
                if long <= limit && best.get(&to).is_none_or(|b| long < *b) {
                    best.insert(to, long);
                    // Positive floats sort the same way as their bits.
                    queue.push((std::cmp::Reverse(long.to_bits()), to));
                }
            }
        }
        best
    }
}

fn area(outline: &[P]) -> f64 {
    let next = outline.iter().cycle().skip(1);
    outline.iter().zip(next).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum::<f64>() / 2.0
}

fn contains(outline: &[P], p: P) -> bool {
    let next = outline.iter().cycle().skip(1);
    let crosses = |a: &P, b: &P| (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
    outline.iter().zip(next).filter(|(a, b)| crosses(a, b)).count() % 2 == 1
}

/// Straight lines that close gaps of up to `gap` between loose ends and other
/// lines. The width of the strokes doesn't count as part of a gap.
fn closures(lines: &[Line], gap: f64) -> Vec<[P; 2]> {
    let finder = Finder::new(lines);
    let graph = divide(lines, &finder);
    let mut joined = vec![vec![]; graph.points.len()];
    for (i, e) in graph.edges.iter().enumerate() {
        joined[e.ends[0]].push(i);
        if e.ends[1] != e.ends[0] {
            joined[e.ends[1]].push(i);
        }
    }
    // The edges of each line, in order, to look up places on it.
    let mut parts: Vec<Vec<usize>> = vec![vec![]; lines.len()];
    for (i, e) in graph.edges.iter().enumerate() {
        parts[e.line].push(i);
    }
    let lengths: Vec<Vec<f64>> = lines.iter().map(Line::lengths).collect();
    let widest = lines.iter().flat_map(|l| &l.points).map(|p| f64::from(p.width) / 2.0).fold(0.0, f64::max);
    struct End {
        point: usize,
        half: f64,
    }
    let loose: Vec<End> = (0..graph.points.len())
        .filter(|p| joined[*p].len() == 1)
        .filter_map(|p| {
            let e = &graph.edges[joined[p][0]];
            // A closed loop meets itself, so it isn't loose.
            let along = if e.ends[0] == p { e.from } else { e.to };
            (e.ends[0] != e.ends[1]).then(|| End { point: p, half: lines[e.line].half(along) })
        })
        .collect();

    let mut out: Vec<[P; 2]> = vec![];
    for end in &loose {
        let p = graph.points[end.point];
        let limit = gap + end.half + widest;
        let walk = graph.walk(end.point, ROUND * limit, &joined);
        let far = |way: Option<f64>, d: f64| way.is_none_or(|way| way > ROUND * d);

        let other_ends = loose.iter().filter(|o| o.point != end.point).filter_map(|o| {
            let d = length(p, graph.points[o.point]);
            (d <= gap + end.half + o.half && far(walk.get(&o.point).copied(), d)).then_some((d, graph.points[o.point]))
        });
        let nearest_end = other_ends.min_by(|a, b| a.0.total_cmp(&b.0));

        let mut nearest_line: Option<(f64, P)> = None;
        for (i, j) in finder.near(p, limit) {
            let [a, b] = [lines[i].pieces[j], lines[i].pieces[j + 1]];
            let d = distance(p, a.0, b.0);
            if d > limit || nearest_line.is_some_and(|n| n.0 <= d) {
                continue;
            }
            let v = [b.0[0] - a.0[0], b.0[1] - a.0[1]];
            let size = v[0] * v[0] + v[1] * v[1];
            let t = (((p[0] - a.0[0]) * v[0] + (p[1] - a.0[1]) * v[1]) / size.max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
            let (at, along) = (mix(a.0, b.0, t), a.1 + (b.1 - a.1) * t);
            if d > gap + end.half + lines[i].half(along) {
                continue;
            }
            // How far it is along the lines to get there.
            let edge = parts[i].iter().map(|e| &graph.edges[*e]).find(|e| (e.from..=e.to).contains(&along));
            let way = edge.and_then(|e| {
                let place = |along| lines[i].travelled(&lengths[i], along);
                let part = (place(along) - place(e.from)).clamp(0.0, e.length);
                let mut ways = vec![];
                ways.extend(walk.get(&e.ends[0]).map(|w| w + part));
                ways.extend(walk.get(&e.ends[1]).map(|w| w + e.length - part));
                if e.ends[0] == end.point {
                    ways.push(part);
                }
                if e.ends[1] == end.point {
                    ways.push(e.length - part);
                }
                ways.into_iter().min_by(f64::total_cmp)
            });
            if far(way, d) {
                nearest_line = Some((d, at));
            }
        }
        // Two ends belong together, even if a line is a little closer.
        let target = match (nearest_end, nearest_line) {
            (Some(e), Some(l)) if e.0 > 2.0 * l.0 => l.1,
            (Some(e), _) => e.1,
            (None, Some(l)) => l.1,
            (None, None) => continue,
        };
        let same = |c: &[P; 2]| length(c[0], target) <= SAME && length(c[1], p) <= SAME;
        if length(p, target) > SAME && !out.iter().any(same) {
            out.push([p, target]);
        }
    }
    out
}

fn usable(lines: &[Stroke]) -> Vec<Line> {
    let mut out: Vec<Line> = vec![];
    for line in lines {
        let repeated = out.iter().any(|l| l.points == line.points);
        let mut points = line.points.clone();
        // Points in the same place have no direction between them.
        points.dedup_by(|b, a| a.path.position == b.path.position && a.path.handle_out == [0.0; 2] && b.path.handle_in == [0.0; 2]);
        if points.len() > 1 && !repeated {
            out.push(Line::new(points));
        }
    }
    out
}

/// The gaps that `find` will close.
pub fn gaps(lines: &[Stroke], gap: f32) -> Vec<[[f32; 2]; 2]> {
    let closures = closures(&usable(lines), gap.into());
    closures.into_iter().map(|c| c.map(|p| p.map(|n| n as f32))).collect()
}

/// The outline of the area around a point, followed by those of any holes in
/// it. Returns `None` if the area isn't closed.
pub fn find(lines: &[Stroke], point: [f32; 2], gap: f32) -> Option<Vec<Vec<PathPoint>>> {
    let mut lines = usable(lines);
    let straight = |p: P| {
        let position = p.map(|n| n as f32);
        StrokePoint { path: PathPoint { position, ..Default::default() }, width: 0.0 }
    };
    let closures = closures(&lines, gap.into());
    lines.extend(closures.into_iter().map(|c| Line {
        points: c.map(straight).to_vec(),
        // Not rounded, so that it still ends exactly on its target.
        pieces: vec![(c[0], 0.0), (c[1], 1.0)],
    }));
    let mut graph = divide(&lines, &Finder::new(&lines));
    graph.trim();

    let p = point.map(f64::from);
    let outlines: Vec<(Vec<Side>, Vec<P>, f64)> = graph
        .outlines()
        .into_iter()
        .map(|outline| {
            let pieces = graph.pieces(&outline);
            let size = area(&pieces);
            (outline, pieces, size)
        })
        .collect();
    // Areas have a positive size. Going round the outside of lines is negative.
    let inner = outlines.iter().filter(|o| o.2 > SAME && contains(&o.1, p)).min_by(|a, b| a.2.total_cmp(&b.2))?;
    // Anything drawn inside, that isn't joined to the outline, makes a hole.
    // An outline shares points with whatever it is joined to.
    let ends = |outline: &[Side]| -> Vec<usize> { outline.iter().map(|s| graph.edges[s / 2].ends[s % 2]).collect() };
    let border = ends(&inner.0);
    let inside: Vec<_> = outlines
        .iter()
        .filter(|o| o.2 < -SAME && -o.2 < inner.2 && contains(&inner.1, o.1[0]) && !contains(&o.1, p))
        .filter(|o| !ends(&o.0).iter().any(|e| border.contains(e)))
        .collect();
    let direct = inside.iter().filter(|o| !inside.iter().any(|other| other.2 < o.2 && contains(&other.1, o.1[0])));
    Some([&inner.0].into_iter().chain(direct.map(|o| &o.0)).map(|o| contour(&graph, &lines, o)).collect())
}

/// Straight pieces along a fill's outlines.
fn flat(contours: &[Vec<PathPoint>]) -> Vec<Vec<P>> {
    let closed = |contour: &Vec<PathPoint>| {
        let points = contour.iter().chain(contour.first()).map(|p| StrokePoint { path: *p, width: 0.0 }).collect();
        Line::new(points).pieces.into_iter().map(|p| p.0).collect()
    };
    contours.iter().filter(|c| c.len() > 1).map(closed).collect()
}

/// Whether a fill covers a point.
pub fn covers(contours: &[Vec<PathPoint>], point: [f32; 2]) -> bool {
    let p = point.map(f64::from);
    // The outlines `find` makes don't overlap, so counting them is enough.
    flat(contours).iter().filter(|c| contains(c, p)).count() % 2 == 1
}

/// Whether two fills cover the same area, or nearly.
pub fn alike(a: &[Vec<PathPoint>], b: &[Vec<PathPoint>]) -> bool {
    let measure = |contours: &[Vec<PathPoint>]| {
        let flat = flat(contours);
        let size: f64 = flat.iter().map(|c| area(c)).sum::<f64>().abs();
        let edge = |i: usize, pick: fn(f64, f64) -> f64, start| flat.iter().flatten().map(|p| p[i]).fold(start, pick);
        let (low, high) = (f64::INFINITY, f64::NEG_INFINITY);
        (size, [edge(0, f64::min, low), edge(1, f64::min, low), edge(0, f64::max, high), edge(1, f64::max, high)])
    };
    let (a, b) = (measure(a), measure(b));
    let slack = 0.01 * a.0.max(b.0);
    (a.0 - b.0).abs() <= slack && a.1.iter().zip(b.1).all(|(a, b)| (a - b).abs() <= slack.sqrt())
}

/// Joins the curves along an outline into a closed path.
fn contour(graph: &Graph, lines: &[Line], outline: &[Side]) -> Vec<PathPoint> {
    let mut out: Vec<PathPoint> = vec![];
    for side in outline {
        let e = &graph.edges[side / 2];
        let mut path: Vec<PathPoint> = part(&lines[e.line].points, e.from, e.to).iter().map(|p| p.path).collect();
        let (Some(last), true) = (path.len().checked_sub(1), path.len() > 1) else { continue };
        for (i, end) in [(0, e.ends[0]), (last, e.ends[1])] {
            path[i].position = graph.points[end].map(|n| n as f32);
        }
        if side % 2 == 1 {
            path.reverse();
            path.iter_mut().for_each(|p| std::mem::swap(&mut p.handle_in, &mut p.handle_out));
        }
        // Each curve starts where the last one ended.
        if let Some(joint) = out.last_mut() {
            joint.handle_out = path[0].handle_out;
            path.remove(0);
        }
        out.extend(path);
    }
    // The path closes by itself, so its last point is its first.
    if out.len() > 1 {
        let last = out.pop().expect("not empty");
        out[0].handle_in = last.handle_in;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_api::shape::Shape;
    use studio_model::{Color, Id};

    const COLOR: Color = Color::Fixed { space: String::new(), rgba: [1.0; 4] };

    fn stroke(points: &[[f32; 2]], width: f32) -> Stroke {
        let point = |p: &[f32; 2]| StrokePoint { path: PathPoint { position: *p, ..Default::default() }, width };
        Stroke { id: Id::new("s"), color: COLOR, points: points.iter().map(point).collect(), pencil: None, brush: vec![], extra: vec![] }
    }
    /// A circle from four curves, from one angle to another in quarter turns.
    fn circle(center: [f32; 2], radius: f32, from: f32, to: f32) -> Stroke {
        let steps = ((to - from).ceil() as usize).max(1);
        let turn = (to - from) / steps as f32 * std::f32::consts::FRAC_PI_2;
        let handle = radius * 4.0 / 3.0 * (turn / 4.0).tan();
        let mut out = stroke(&vec![[0.0; 2]; steps + 1], 0.0);
        for (i, p) in out.points.iter_mut().enumerate() {
            let (sin, cos) = (from * std::f32::consts::FRAC_PI_2 + i as f32 * turn).sin_cos();
            let handle = [-sin * handle, cos * handle];
            p.path.position = [center[0] + cos * radius, center[1] + sin * radius];
            p.path.handle_out = if i < steps { handle } else { [0.0; 2] };
            p.path.handle_in = if i > 0 { handle.map(|n| -n) } else { [0.0; 2] };
        }
        out
    }
    /// The size of a fill, counting each part once, from its curves.
    fn size(contours: &[Vec<PathPoint>]) -> f64 {
        let shape = Shape::fill(contours, &COLOR).unwrap();
        // The area under each curve.
        let under = |c: &[f32; 8]| {
            let [x0, y0, x1, y1, x2, y2] = [0, 1, 2, 3, 4, 5].map(|i| f64::from(c[i]));
            (x0 * (2.0 * y1 + y2 - 3.0 * y0) + 2.0 * x1 * (y2 - y0) + x2 * (3.0 * y2 - 2.0 * y1 - y0)) / 6.0
        };
        shape.curves.iter().map(under).sum()
    }
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01 * b.abs().max(1.0)
    }

    #[test]
    fn crossing_lines_divide_the_page_and_loose_ends_are_ignored() {
        // Like # with the ends sticking out.
        let lines = [
            stroke(&[[0.0, 20.0], [100.0, 20.0]], 0.0),
            stroke(&[[0.0, 80.0], [100.0, 80.0]], 0.0),
            stroke(&[[20.0, 0.0], [20.0, 100.0]], 0.0),
            stroke(&[[80.0, 0.0], [80.0, 100.0]], 0.0),
            // Hatching that isn't part of any outline.
            stroke(&[[40.0, 40.0], [60.0, 60.0]], 0.0),
            // One that is joined at one end.
            stroke(&[[30.0, 20.0], [35.0, 50.0]], 0.0),
        ];
        for gap in [0.0, 5.0] {
            let area = find(&lines, [50.0, 45.0], gap).unwrap();
            assert_eq!(area.len(), 1);
            assert!(close(size(&area), 3600.0), "{gap}: {}", size(&area));
        }
        assert_eq!(find(&lines, [10.0, 50.0], 5.0), None);
    }

    #[test]
    fn neighbouring_areas_share_the_same_curves() {
        let mut lines = vec![circle([50.0, 50.0], 40.0, 0.0, 4.0)];
        let mut divider = stroke(&[[50.0, 0.0], [50.0, 100.0]], 0.0);
        (divider.points[0].path.handle_out, divider.points[1].path.handle_in) = ([40.0, 30.0], [-40.0, -30.0]);
        lines.push(divider);
        let (left, right) = (find(&lines, [30.0, 50.0], 0.0).unwrap(), find(&lines, [70.0, 50.0], 0.0).unwrap());
        let whole = std::f64::consts::PI * 1600.0;
        assert!(close(size(&left) + size(&right), whole), "{} {}", size(&left), size(&right));
        // Every curve of the divider appears in both, in opposite directions.
        let curves = |c: &[Vec<PathPoint>]| -> Vec<[[f32; 2]; 4]> {
            let c = &c[0];
            (0..c.len()).map(|i| (c[i], c[(i + 1) % c.len()])).map(|(a, b)| [a.position, a.handle_out, b.handle_in, b.position]).collect()
        };
        let back: Vec<_> = curves(&right).into_iter().map(|[a, b, c, d]| [d, c, b, a]).collect();
        let shared = curves(&left).into_iter().filter(|c| back.contains(c)).count();
        assert_eq!(shared, 1, "{:?}\n{back:?}", curves(&left));
    }

    #[test]
    fn small_gaps_are_closed_and_large_ones_are_not() {
        // A circle with an opening about 7.9 wide.
        let open = [circle([0.0, 0.0], 50.0, 0.1, 4.0)];
        assert_eq!(find(&open, [0.0, 0.0], 5.0), None);
        let area = find(&open, [0.0, 0.0], 10.0).unwrap();
        assert!(close(size(&area), std::f64::consts::PI * 2500.0), "{}", size(&area));
        assert_eq!((gaps(&open, 5.0).len(), gaps(&open, 10.0).len()), (0, 1));
        // The width of the strokes closes it without any help.
        let mut thick = open.clone();
        thick[0].points.iter_mut().for_each(|p| p.width = 8.0);
        assert!(find(&thick, [0.0, 0.0], 0.0).is_some());
        // An end that stops short of the middle of another line.
        let lines = [
            stroke(&[[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0], [0.0, 0.0]], 0.0),
            stroke(&[[50.0, 4.0], [50.0, 97.0]], 0.0),
        ];
        assert!(close(size(&find(&lines, [20.0, 50.0], 5.0).unwrap()), 5000.0));
        assert!(close(size(&find(&lines, [20.0, 50.0], 2.0).unwrap()), 10000.0));
    }

    #[test]
    fn loose_ends_beside_a_crossing_do_not_cut_slivers() {
        let mut lines = vec![stroke(&[[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0], [0.0, 0.0]], 0.0)];
        // Both ends reach a little too far, at an angle.
        lines.push(stroke(&[[-6.0, 44.0], [106.0, 56.0]], 0.0));
        lines.push(stroke(&[[40.0, 104.0], [46.0, 94.0]], 0.0));
        assert_eq!(gaps(&lines, 10.0), Vec::<[[f32; 2]; 2]>::new());
        let area = find(&lines, [50.0, 75.0], 10.0).unwrap();
        assert!(close(size(&area), 5000.0), "{}", size(&area));
    }

    #[test]
    fn shapes_inside_make_holes_but_not_the_shapes_inside_them() {
        let lines = [
            circle([0.0, 0.0], 100.0, 0.0, 4.0),
            circle([-40.0, 0.0], 20.0, 0.0, 4.0),
            circle([-40.0, 0.0], 10.0, 0.0, 4.0),
            circle([40.0, 0.0], 20.0, 0.0, 4.0),
            circle([500.0, 0.0], 20.0, 0.0, 4.0),
        ];
        let pi = std::f64::consts::PI;
        let area = find(&lines, [0.0, 60.0], 1.0).unwrap();
        assert_eq!(area.len(), 3);
        assert!(close(size(&area), pi * (10000.0 - 800.0)), "{}", size(&area));
        assert!(close(size(&find(&lines, [-40.0, 15.0], 1.0).unwrap()), pi * 300.0));
        assert!(close(size(&find(&lines, [-40.0, 0.0], 1.0).unwrap()), pi * 100.0));
        assert_eq!(find(&lines, [300.0, 0.0], 1.0), None);
    }

    #[test]
    fn fills_can_be_found_and_compared() {
        let ring = [circle([0.0, 0.0], 50.0, 0.0, 4.0), circle([0.0, 0.0], 20.0, 0.0, 4.0)];
        let (outer, inner) = (find(&ring, [30.0, 0.0], 0.0).unwrap(), find(&ring, [0.0, 0.0], 0.0).unwrap());
        assert!(covers(&outer, [30.0, 5.0]) && !covers(&outer, [0.0, 5.0]) && !covers(&outer, [60.0, 0.0]));
        assert!(covers(&inner, [0.0, 5.0]) && !alike(&inner, &outer));
        let again = find(&ring, [-10.0, 35.0], 0.0).unwrap();
        assert!(alike(&outer, &again));
    }

    #[test]
    fn a_scribble_is_divided_completely() {
        let mut seed = 5u64;
        let mut random = |size: f32| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 40) as f32 / (1u64 << 24) as f32 * size
        };
        for round in 0..6 {
            let mut scribble = stroke(&vec![[0.0; 2]; 30], 0.0);
            for p in &mut scribble.points {
                p.path.position = [random(100.0), random(100.0)];
                let handle = [random(60.0) - 30.0, random(60.0) - 30.0];
                (p.path.handle_out, p.path.handle_in) = (handle, handle.map(|n| -n));
            }
            let lines = [scribble, stroke(&[[-50.0, -50.0], [150.0, -50.0], [150.0, 150.0], [-50.0, 150.0], [-50.0, -50.0]], 0.0)];
            let prepared = usable(&lines);
            let mut graph = divide(&prepared, &Finder::new(&prepared));
            graph.trim();
            let sizes: Vec<f64> = graph.outlines().iter().map(|o| area(&graph.pieces(o))).collect();
            // The areas inside the scribble add up to the way round its outside.
            assert!(sizes.iter().sum::<f64>().abs() < 1e-3, "round {round}: {}", sizes.iter().sum::<f64>());
            for _ in 0..20 {
                let p = [random(180.0) - 40.0, random(180.0) - 40.0];
                let area = find(&lines, p, 0.0).unwrap_or_else(|| panic!("round {round}: nothing at {p:?}"));
                assert!(size(&area) > 0.0 && size(&area) < 40001.0);
            }
        }
    }
}
