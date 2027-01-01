use super::{numbers, saved};
use studio_api::{Description, Interact};
use studio_api::icons;
use studio_api::{
    Action, Area, Changes, Drag, Eval, GpuType, GpuValue, Handle, Line, Look, MapResult, NodeType, Overlay, Pointer, Role, Setting, Style,
    Tool,
};

/// Warps its input with a grid of points. The user first drags a frame around
/// the part to warp. Moving a point then takes the area around it along. What
/// is just outside the grid stretches along, less and less with the distance.
///
/// The frame is saved as `frame`. The numbers `x0_0`, `y0_0` and so on, by
/// column and row, say how far each point has moved, so they can be animated.
pub struct MeshWarp;

const PLACE: &str = "place";
const SETUP: &str = "setup";

type P = [f32; 2];

/// How finely each cell of the grid is divided.
const PARTS: usize = 6;
/// To find the triangle at a point quickly, the picture is divided into squares.
/// This is the most along one side.
const SQUARES: f32 = 96.0;

fn frame(eval: &Eval) -> Option<[f32; 4]> {
    let frame: [f32; 4] = numbers(eval.value("frame")).try_into().ok()?;
    (frame[2] > frame[0] && frame[3] > frame[1]).then_some(frame)
}

/// The number of cells across and down.
fn cells(eval: &Eval) -> [usize; 2] {
    ["columns", "rows"].map(|n| eval.number(n, 3.0).round().clamp(1.0, 12.0) as usize)
}

/// The grid on this frame.
struct Grid {
    frame: [f32; 4],
    cells: [usize; 2],
    /// How far each point has moved, row by row.
    moved: Vec<P>,
}

fn name(x: usize, y: usize) -> [String; 2] {
    [format!("x{x}_{y}"), format!("y{x}_{y}")]
}

impl Grid {
    fn new(eval: &Eval) -> Option<Grid> {
        let (frame, cells) = (frame(eval)?, cells(eval));
        let places = (0..=cells[1]).flat_map(|y| (0..=cells[0]).map(move |x| (x, y)));
        let moved = places.map(|(x, y)| name(x, y).map(|n| eval.number(&n, 0.0))).collect();
        Some(Grid { frame, cells, moved })
    }

    fn moved(&self, x: usize, y: usize) -> P {
        self.moved[y * (self.cells[0] + 1) + x]
    }
    /// Where a place in the grid was, counted in cells.
    fn start(&self, x: f32, y: f32) -> P {
        let [l, t, r, b] = self.frame;
        [l + (r - l) * x / self.cells[0] as f32, t + (b - t) * y / self.cells[1] as f32]
    }
    fn point(&self, x: usize, y: usize) -> P {
        let (p, m) = (self.start(x as f32, y as f32), self.moved(x, y));
        [p[0] + m[0], p[1] + m[1]]
    }

    /// How far a place between the points has moved. This is smooth, and passes
    /// through every point.
    fn moved_at(&self, x: f32, y: f32) -> P {
        let split = |n: f32, count: usize| {
            let i = (n.floor().max(0.0) as usize).min(count - 1);
            (i, n - i as f32)
        };
        let ((i, u), (j, v)) = (split(x, self.cells[0]), split(y, self.cells[1]));
        let weights = |t: f32| {
            let (t2, t3) = (t * t, t * t * t);
            [-t3 + 2.0 * t2 - t, 3.0 * t3 - 5.0 * t2 + 2.0, -3.0 * t3 + 4.0 * t2 + t, t3 - t2].map(|w| w / 2.0)
        };
        // Past the edges, it goes on in a straight line.
        let at = |x: i64, y: i64| {
            let [w, h] = self.cells.map(|c| c as i64);
            let (cx, cy) = (x.clamp(0, w), y.clamp(0, h));
            let p = |x: i64, y: i64| self.moved(x as usize, y as usize);
            let (base, across, down) = (p(cx, cy), p((2 * cx - x).clamp(0, w), cy), p(cx, (2 * cy - y).clamp(0, h)));
            [0, 1].map(|k| 3.0 * base[k] - across[k] - down[k])
        };
        let (wu, wv) = (weights(u), weights(v));
        let mut out = [0.0; 2];
        for (b, wv) in wv.iter().enumerate() {
            for (a, wu) in wu.iter().enumerate() {
                let p = at(i as i64 + a as i64 - 1, j as i64 + b as i64 - 1);
                (0..2).for_each(|k| out[k] += wu * wv * p[k]);
            }
        }
        out
    }
    fn place_at(&self, x: f32, y: f32) -> P {
        let (p, m) = (self.start(x, y), self.moved_at(x, y));
        [p[0] + m[0], p[1] + m[1]]
    }

    /// The grid as triangles, for the shader, or nothing if no point has moved.
    fn mesh(&self) -> Option<Mesh> {
        let most = self.moved.iter().map(|m| m[0].hypot(m[1])).fold(0.0, f32::max);
        if most == 0.0 {
            return None;
        }
        // One more ring of points around the grid stays where it is.
        let [l, t, r, b] = self.frame;
        let away = (3.0 * most).max((r - l).max(b - t) / 2.0);
        let size = self.cells.map(|c| c * PARTS + 3);
        let place = |i: usize, k: usize| (i.clamp(1, size[k] - 2) - 1) as f32 / PARTS as f32;
        let past = |i: usize, k: usize| if i == 0 { -away } else if i == size[k] - 1 { away } else { 0.0 };
        let points = (0..size[0] * size[1]).map(|n| {
            let (i, j) = (n % size[0], n / size[0]);
            let ((x, y), (dx, dy)) = ((place(i, 0), place(j, 1)), (past(i, 0), past(j, 1)));
            let start = self.start(x, y);
            let moved = if dx == 0.0 && dy == 0.0 { self.moved_at(x, y) } else { [0.0; 2] };
            Corner { at: [start[0] + dx + moved[0], start[1] + dy + moved[1]], back: moved.map(|m| -m) }
        });
        let points: Vec<Corner> = points.collect();
        let quads = (0..size[1] - 1).flat_map(|j| (0..size[0] - 1).map(move |i| j * size[0] + i));
        let triangles = quads.flat_map(|n| {
            let [a, b, c, d] = [n, n + 1, n + size[0], n + size[0] + 1].map(|n| points[n]);
            [[a, b, d], [a, d, c]]
        });
        let mut triangles: Vec<[Corner; 3]> = triangles.collect();
        // Where the grid folds over itself, the parts that aren't turned over are
        // in front, and of those, the ones that moved the furthest.
        let depth = |t: &[Corner; 3]| {
            let moved: f32 = t.iter().map(|c| c.back[0].hypot(c.back[1])).sum();
            (cross(t[0].at, t[1].at, t[2].at) <= 0.0, -moved)
        };
        triangles.sort_by(|a, b| {
            let (a, b) = (depth(a), depth(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        });
        Some(Mesh::new(triangles))
    }
}

/// A corner of a triangle, and the way from there to its place in the drawing.
#[derive(Clone, Copy)]
struct Corner {
    at: P,
    back: P,
}

/// Lists for the shader.
struct Mesh {
    /// `[left, top, size of a square, squares across, squares down]`
    grid: Vec<f32>,
    /// Where the part for each square starts in `list`, and then its end.
    starts: Vec<f32>,
    /// The triangles that touch each square, front to back.
    list: Vec<f32>,
    /// `at` and `back` of three corners each.
    triangles: Vec<f32>,
}

fn cross(a: P, b: P, p: P) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

/// How much each corner of a triangle counts at a point, if it is inside.
fn weights([a, b, c]: [P; 3], p: P) -> Option<[f32; 3]> {
    let area = cross(a, b, c);
    let w = [cross(b, c, p) / area, cross(c, a, p) / area, cross(a, b, p) / area];
    w.iter().all(|w| *w >= -1e-4).then_some(w)
}

impl Mesh {
    fn new(triangles: Vec<[Corner; 3]>) -> Mesh {
        let all = || triangles.iter().flatten();
        let low = [0, 1].map(|k| all().map(|c| c.at[k]).fold(f32::INFINITY, f32::min));
        let high = [0, 1].map(|k| all().map(|c| c.at[k]).fold(f32::NEG_INFINITY, f32::max));
        let step = ((high[0] - low[0]).max(high[1] - low[1]) / SQUARES).max(1e-3);
        let size = [0, 1].map(|k| (((high[k] - low[k]) / step).ceil() as usize).max(1));
        let mut squares: Vec<Vec<f32>> = vec![vec![]; size[0] * size[1]];
        for (n, triangle) in triangles.iter().enumerate() {
            let range = |k: usize| {
                let places = triangle.map(|c| (c.at[k] - low[k]) / step);
                let (from, to) = (places.iter().copied().fold(f32::INFINITY, f32::min), places.iter().copied().fold(0.0, f32::max));
                // A little more, so that rounding doesn't leave gaps.
                ((from - 0.01).max(0.0) as usize).min(size[k] - 1)..=((to + 0.01) as usize).min(size[k] - 1)
            };
            for y in range(1) {
                for x in range(0) {
                    let square = [x as f32, y as f32];
                    if touches(triangle.map(|c| [0, 1].map(|k| (c.at[k] - low[k]) / step - square[k]))) {
                        squares[y * size[0] + x].push(n as f32);
                    }
                }
            }
        }
        let mut starts = vec![0.0];
        for square in &squares {
            starts.push(starts[starts.len() - 1] + square.len() as f32);
        }
        Mesh {
            grid: vec![low[0], low[1], step, size[0] as f32, size[1] as f32],
            starts,
            list: squares.concat(),
            triangles: triangles.iter().flatten().flat_map(|c| [c.at, c.back].concat()).collect(),
        }
    }
}

/// Whether a triangle can touch the square from 0 to 1. Leaves out those that
/// are completely on the other side of one of their edges.
fn touches(t: [P; 3]) -> bool {
    let turn = cross(t[0], t[1], t[2]).signum();
    (0..3).all(|i| {
        let (a, b) = (t[i], t[(i + 1) % 3]);
        let slack = 0.02 * (b[0] - a[0]).hypot(b[1] - a[1]);
        [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]].iter().any(|p| cross(a, b, *p) * turn >= -slack)
    })
}

/// What `evaluate` returned, unless nothing is warped.
struct Lists<'a> {
    grid: &'a [f32],
    starts: &'a [f32],
    list: &'a [f32],
    triangles: &'a [f32],
}

fn lists(values: &[GpuValue]) -> Option<Lists<'_>> {
    match values {
        [GpuValue::Numbers(grid), GpuValue::Numbers(starts), GpuValue::Numbers(list), GpuValue::Numbers(triangles)] if grid.len() == 5 => {
            Some(Lists { grid, starts, list, triangles })
        }
        _ => None,
    }
}

impl Lists<'_> {
    /// Where a triangle is in the picture, and the ways to the drawing.
    fn triangle(&self, n: usize) -> ([P; 3], [P; 3]) {
        let t = &self.triangles[n * 12..n * 12 + 12];
        ([0, 4, 8].map(|i| [t[i], t[i + 1]]), [2, 6, 10].map(|i| [t[i], t[i + 1]]))
    }
    /// Goes from the picture to the drawing. The shader does the same.
    fn to_input(&self, p: P) -> P {
        let [x, y] = [0, 1].map(|k| ((p[k] - self.grid[k]) / self.grid[2]).floor());
        if x < 0.0 || y < 0.0 || x >= self.grid[3] || y >= self.grid[4] {
            return p;
        }
        let square = (y * self.grid[3] + x) as usize;
        for n in &self.list[self.starts[square] as usize..self.starts[square + 1] as usize] {
            let (at, back) = self.triangle(*n as usize);
            if let Some(w) = weights(at, p) {
                return [0, 1].map(|k| p[k] + w[0] * back[0][k] + w[1] * back[1][k] + w[2] * back[2][k]);
            }
        }
        p
    }
    /// Goes from the drawing to the picture, if it shows there.
    fn to_output(&self, q: P) -> Option<P> {
        let ways = (0..self.triangles.len() / 12).filter_map(|n| {
            let (at, back) = self.triangle(n);
            let from: [P; 3] = std::array::from_fn(|i| [0, 1].map(|k| at[i][k] + back[i][k]));
            let w = weights(from, q)?;
            Some([0, 1].map(|k| w[0] * at[0][k] + w[1] * at[1][k] + w[2] * at[2][k]))
        });
        let mut found = false;
        for p in ways {
            found = true;
            // Another part of the grid can be in front of this one.
            let back = self.to_input(p);
            if (back[0] - q[0]).hypot(back[1] - q[1]) < 0.5 {
                return Some(p);
            }
        }
        (!found).then_some(q)
    }
}

fn outline([l, t, r, b]: [f32; 4], style: Style) -> Line {
    Line { points: vec![[l, t], [r, t], [r, b], [l, b], [l, t]], style }
}
/// A frame from any two opposite corners.
fn sorted([a, b, c, d]: [f32; 4]) -> [f32; 4] {
    [a.min(c), b.min(d), a.max(c), b.max(d)]
}

impl NodeType for MeshWarp {
    fn describe(&self) -> Description {
        Description {
            label: "Mesh warp".into(),
            group: "Deform".into(),
            about: "Warps a drawing with a grid of points".into(),
            settings: const { &[Setting::count("columns", "Columns", 3.0, 1.0, 12.0), Setting::count("rows", "Rows", 3.0, 1.0, 12.0)] }.into(),
            tools: const { &[
                Tool::new(PLACE, "Place mesh", "Drag a frame around the part to warp", icons::MESH),
                Tool::new(SETUP, "Adjust frame", "This is the drawing without warping. Drag the corners to fit it. Esc or the button again goes back to animating", icons::ADJUST),
            ] }.into(),
            params: vec![("grid", GpuType::Numbers), ("starts", GpuType::Numbers), ("list", GpuType::Numbers), ("triangles", GpuType::Numbers)].into(),
            kernel: "
fn side(a: vec2f, b: vec2f, p: vec2f) -> f32 {
    return (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
}

// See `Lists::to_input` in mesh.rs, which does the same.
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    if (params.grid.count < 5u) { return input_image(p, ctx); }
    let square = floor((p - point_at(params.grid, 0u)) / number_at(params.grid, 2u));
    let size = vec2f(number_at(params.grid, 3u), number_at(params.grid, 4u));
    if (any(square < vec2f(0.0)) || any(square >= size)) { return input_image(p, ctx); }
    let index = u32(square.y) * u32(size.x) + u32(square.x);
    let end = u32(number_at(params.starts, index + 1u));
    for (var i = u32(number_at(params.starts, index)); i < end; i++) {
        // Six points: the place of a corner, and the way back from it, three times.
        let t = 6u * u32(number_at(params.list, i));
        let a = point_at(params.triangles, t);
        let b = point_at(params.triangles, t + 2u);
        let c = point_at(params.triangles, t + 4u);
        let w = vec3f(side(b, c, p), side(c, a, p), side(a, b, p)) / side(a, b, c);
        if (all(w >= vec3f(-1e-4))) {
            let back = w.x * point_at(params.triangles, t + 1u) + w.y * point_at(params.triangles, t + 3u)
                + w.z * point_at(params.triangles, t + 5u);
            return input_image(p + back, ctx);
        }
    }
    return input_image(p, ctx);
}".into(),
            ..Description::new("core.mesh", Role::PerLayer)
        }
    }
    fn more_numbers(&self, eval: &Eval) -> Vec<(String, f32)> {
        if frame(eval).is_none() {
            return vec![];
        }
        let [w, h] = cells(eval);
        (0..=h).flat_map(|y| (0..=w).flat_map(move |x| name(x, y))).map(|n| (n, 0.0)).collect()
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        // While the frame is being set up, the drawing shows as it is.
        let mesh = Grid::new(eval).filter(|_| eval.tool.is_none()).and_then(|g| g.mesh());
        let lists = mesh.map_or(Default::default(), |m| [m.grid, m.starts, m.list, m.triangles]);
        lists.map(|list| GpuValue::Numbers(list.into())).into()
    }
    fn area(&self, values: &[GpuValue], input: Area) -> Area {
        let Some(lists) = lists(values) else { return input };
        // Nothing moves further than the corner that moves furthest.
        input.grown(lists.triangles.as_chunks::<4>().0.iter().map(|c| c[2].hypot(c[3])).fold(0.0, f32::max))
    }
    fn to_input(&self, values: &[GpuValue], p: P) -> MapResult {
        MapResult::Point(lists(values).map_or(p, |l| l.to_input(p)))
    }
    fn to_output(&self, values: &[GpuValue], q: P) -> MapResult {
        match lists(values) {
            Some(lists) => lists.to_output(q).map_or(MapResult::Outside, MapResult::Point),
            None => MapResult::Point(q),
        }
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for MeshWarp {
    fn first_tool(&self, eval: &Eval) -> Option<&'static str> {
        frame(eval).is_none().then_some(PLACE)
    }
    fn pointer(&self, eval: &Eval, pointer: &Pointer) -> Changes {
        let [x, y] = pointer.at;
        if eval.tool != Some(PLACE) {
            return if pointer.action == Action::Cancel { Changes::none().switch_to(None) } else { Changes::none() };
        }
        let draft: Option<[f32; 4]> = numbers(eval.value("draft")).try_into().ok();
        match (pointer.action, draft) {
            (Action::Press | Action::DoublePress, _) => Changes::none().save("draft", saved([x, y, x, y])),
            (Action::Drag, Some([a, b, ..])) => Changes::none().save("draft", saved([a, b, x, y])),
            (Action::Release, Some([a, b, ..])) => {
                let new = sorted([a, b, x, y]);
                let small = 8.0 * eval.unit;
                if new[2] - new[0] < small || new[3] - new[1] < small {
                    return Changes::none().remove("draft");
                }
                let old = self.more_numbers(eval).into_iter().map(|n| n.0);
                Changes::none().save("frame", saved(new)).remove("draft").reset(old).switch_to(None)
            }
            (Action::Cancel, _) => Changes::none().remove("draft").switch_to(None),
            _ => Changes::none(),
        }
    }
    fn overlay(&self, eval: &Eval) -> Overlay {
        if eval.tool == Some(PLACE) {
            let draft: Option<[f32; 4]> = numbers(eval.value("draft")).try_into().ok();
            return Overlay { lines: draft.map(|d| outline(d, Style::Main)).into_iter().collect(), handles: vec![] };
        }
        let Some(grid) = Grid::new(eval) else { return Overlay::default() };
        if eval.tool == Some(SETUP) {
            let [l, t, r, b] = grid.frame;
            let corner = |id, at| Handle::new(id, at, Look::Resize, "Move this corner");
            let handles = [[l, t], [r, t], [r, b], [l, b]].into_iter().enumerate().map(|(i, p)| corner(i, p)).collect();
            return Overlay { lines: vec![outline(grid.frame, Style::Main)], handles };
        }
        let [w, h] = grid.cells;
        let steps = |n: usize| (0..=n * PARTS).map(|i| i as f32 / PARTS as f32);
        let mut lines = vec![];
        for (count, length, down) in [(h, w, false), (w, h, true)] {
            for i in 0..=count {
                let place = |s: f32| if down { grid.place_at(i as f32, s) } else { grid.place_at(s, i as f32) };
                let style = if i == 0 || i == count { Style::Main } else { Style::Thin };
                lines.push(Line { points: steps(length).map(place).collect(), style });
            }
        }
        let point = |i: usize| Handle::new(i, grid.point(i % (w + 1), i / (w + 1)), Look::Point, "Warp. With Shift, nearby points come along");
        Overlay { lines, handles: (0..(w + 1) * (h + 1)).map(point).collect() }
    }
    fn drag(&self, eval: &Eval, drag: &Drag) -> Changes {
        let Some(grid) = Grid::new(eval) else { return Changes::none() };
        let [w, h] = grid.cells;
        if eval.tool == Some(SETUP) {
            let mut new = grid.frame;
            new[if matches!(drag.handle, 0 | 3) { 0 } else { 2 }] = drag.to[0];
            new[if drag.handle < 2 { 1 } else { 3 }] = drag.to[1];
            // A corner stops before it passes another one.
            let valid = new[2] > new[0] && new[3] > new[1];
            return if valid { Changes::none().save("frame", saved(new)) } else { Changes::none() };
        }
        if drag.handle >= (w + 1) * (h + 1) {
            return Changes::none();
        }
        let (cx, cy) = (drag.handle % (w + 1), drag.handle / (w + 1));
        let now = grid.point(cx, cy);
        let by = [drag.to[0] - now[0], drag.to[1] - now[1]];
        let mut out = vec![];
        for y in 0..=h {
            for x in 0..=w {
                let away = (x.abs_diff(cx) as f32).hypot(y.abs_diff(cy) as f32);
                let share = if drag.shift { (-0.5 * away * away).exp() } else { f32::from(u8::from(away == 0.0)) };
                if share > 0.01 {
                    let m = grid.moved(x, y);
                    out.extend(name(x, y).into_iter().zip([0, 1].map(|k| m[k] + by[k] * share)));
                }
            }
        }
        Changes::numbers(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_of_the_grid_go_where_they_are_moved() {
        let mut grid = Grid { frame: [0.0, 0.0, 300.0, 200.0], cells: [3, 2], moved: vec![[0.0; 2]; 12] };
        assert!(grid.mesh().is_none());
        grid.moved[5] = [20.0, -10.0];
        grid.moved[11] = [15.0, 25.0];
        let m = grid.mesh().unwrap();
        let values = [m.grid, m.starts, m.list, m.triangles].map(|l| GpuValue::Numbers(l.into()));
        let input = |p| match MeshWarp.to_input(&values, p) {
            MapResult::Point(p) => p,
            other => panic!("{other:?}"),
        };
        let near = |a: P, b: P, most: f32| (a[0] - b[0]).hypot(a[1] - b[1]) < most;
        for y in 0..=2 {
            for x in 0..=3 {
                let (to, from) = (grid.point(x, y), grid.start(x as f32, y as f32));
                assert!(near(input(to), from, 0.05), "{x} {y}: {:?} {from:?}", input(to));
                let MapResult::Point(out) = MeshWarp.to_output(&values, from) else { panic!() };
                assert!(near(out, to, 0.05), "{x} {y}: {out:?} {to:?}");
            }
        }
        // Far away on the side that didn't move, nothing changes.
        assert!(near(input([-500.0, 20.0]), [-500.0, 20.0], 0.01));
    }
}
