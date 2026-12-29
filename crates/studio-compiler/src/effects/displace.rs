use crate::icons;
use crate::{
    Action, Area, Changes, Eval, Field, FieldInput, FieldKind, Gesture, GpuType, GpuValue, Icon, Line, MapResult, NodeType, Overlay, Pointer,
    Preview, Role, Setting, Style, Tool, ViewOption,
};
use std::sync::Arc;
use std::time::Instant;
use studio_model::commands::NodeChange;

/// Pushes its input around with brushes, like "liquify" in photo editors.
///
/// The displacement is a grid over the page. Each point has the way from there
/// to the place in the input that shows there. The grid is one setting, `warp`,
/// so keyframes hold all of it and the picture flows from one to the next.
pub struct Displace;

type P = [f32; 2];

const WARP: &str = "warp";
const FROZEN: &str = "frozen";
const GRID: ViewOption =
    ViewOption { name: "core.displacementGrid", label: "Displacement grid", hint: "Show the grid of a selected Displacement Brush", default: false };

/// Squares of the grid across the page, and past each edge.
const ACROSS: f32 = 128.0;
const MARGIN: usize = 4;

const SIZE: Setting = Setting::size("size", "Size", 200.0, 10.0, 1500.0);
const HARDNESS: Setting = Setting::slider("hardness", "Hardness", 30.0, 0.0, 100.0).hint("How far from its middle the brush has its full strength");
const STRENGTH: Setting = Setting::slider("strength", "Strength", 60.0, 1.0, 100.0).hint("How much each stroke does. Pressing harder with a pen does more");
const SETTINGS: &[Setting] = &[SIZE, HARDNESS, STRENGTH];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Brush {
    Push,
    PushLeft,
    Twirl,
    Pinch,
    Punch,
    Turbulence,
    Restore,
    Freeze,
    Thaw,
}

const TOOLS: [(Brush, Tool); 9] = {
    const fn tool(name: &'static str, label: &'static str, hint: &'static str, icon: Icon) -> Tool {
        Tool { settings: SETTINGS, size: Some("size"), stays: true, ..Tool::new(name, label, hint, icon) }
    }
    [
        (Brush::Push, tool("push", "Push", "Drag to push the picture along", icons::PUSH)),
        (Brush::PushLeft, tool("pushLeft", "Push left", "Pushes to the left of the stroke. With Shift, to the right", icons::PUSH_LEFT)),
        (Brush::Twirl, tool("twirl", "Twirl", "Hold or drag to turn the picture clockwise. With Shift, the other way", icons::TWIRL)),
        (Brush::Pinch, tool("pinch", "Pinch", "Hold or drag to pull the picture together. With Shift, it grows", icons::PINCH)),
        (Brush::Punch, tool("punch", "Punch", "Hold or drag to make the picture grow. With Shift, it pulls together", icons::PUNCH)),
        (Brush::Turbulence, tool("turbulence", "Turbulence", "Hold or drag to stir the picture", icons::TURBULENCE)),
        (Brush::Restore, tool("restore", "Restore", "Brush over changes to take them back bit by bit", icons::RESTORE)),
        (Brush::Freeze, tool("freeze", "Freeze", "Protects an area from the other brushes", icons::FREEZE)),
        (Brush::Thaw, tool("thaw", "Thaw", "Frees an area that is frozen", icons::THAW)),
    ]
};

/// Where the points of the grid are. This depends on the page that the node was
/// made on, and never changes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    corner: f32,
    cell: f32,
    size: [usize; 2],
}

impl Shape {
    fn of(eval: &Eval) -> Shape {
        let [w, h] = [("width", 1920.0), ("height", 1080.0)].map(|(name, page)| eval.number(name, page).clamp(1.0, 1e5));
        // Whichever side is longer has the most squares.
        let cell = w.max(h) / ACROSS;
        Shape { corner: -(MARGIN as f32) * cell, cell, size: [w, h].map(|n| (n / cell).ceil() as usize + 2 * MARGIN + 1) }
    }
    fn count(&self) -> usize {
        self.size[0] * self.size[1]
    }
    fn point(&self, x: usize, y: usize) -> P {
        [x, y].map(|n| self.corner + n as f32 * self.cell)
    }
    /// The points in a square around a place.
    fn around(&self, at: P, radius: f32) -> [std::ops::Range<usize>; 2] {
        [0, 1].map(|k| {
            let end = |n: f32| ((n - self.corner) / self.cell).clamp(0.0, self.size[k] as f32) as usize;
            end(at[k] - radius)..(end(at[k] + radius) + 1).min(self.size[k])
        })
    }
}

/// The value between the points of the grid. The brushes use this one, since it
/// leaves everything as it is where nothing moves.
fn between(shape: &Shape, grid: &[P], p: P) -> P {
    let place = p.map(|n| (n - shape.corner) / shape.cell);
    let corner = place.map(f32::floor);
    let t = [0, 1].map(|k| place[k] - corner[k]);
    let mut out = [0.0; 2];
    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let (x, y) = (corner[0] as i64 + dx, corner[1] as i64 + dy);
        if x < 0 || y < 0 || x >= shape.size[0] as i64 || y >= shape.size[1] as i64 {
            continue;
        }
        let weight = (if dx == 1 { t[0] } else { 1.0 - t[0] }) * (if dy == 1 { t[1] } else { 1.0 - t[1] });
        let value = grid[y as usize * shape.size[0] + x as usize];
        (0..2).for_each(|k| out[k] += weight * value[k]);
    }
    out
}

/// What `evaluate` returned.
struct Warp<'a> {
    corner: f32,
    cell: f32,
    amount: f32,
    size: [i64; 2],
    offsets: &'a [f32],
}

impl Warp<'_> {
    fn of(values: &[GpuValue]) -> Option<Warp<'_>> {
        match values {
            [GpuValue::Vec4([corner, cell, amount, _]), GpuValue::Vec2(size), GpuValue::Numbers(offsets)] if !offsets.is_empty() => {
                Some(Warp { corner: *corner, cell: *cell, amount: *amount, size: size.map(|n| n as i64), offsets })
            }
            _ => None,
        }
    }
    /// The shader does the same: a smooth surface over the nearest nine points.
    fn at(&self, p: P) -> P {
        let place = p.map(|n| (n - self.corner) / self.cell);
        let middle = place.map(|n| (n + 0.5).floor());
        let weights = |k: usize| {
            let t = place[k] - middle[k];
            [0.5 * (0.5 - t) * (0.5 - t), 0.75 - t * t, 0.5 * (0.5 + t) * (0.5 + t)]
        };
        let (wx, wy) = (weights(0), weights(1));
        let mut out = [0.0; 2];
        for (j, wy) in wy.iter().enumerate() {
            for (i, wx) in wx.iter().enumerate() {
                let (x, y) = (middle[0] as i64 + i as i64 - 1, middle[1] as i64 + j as i64 - 1);
                if x >= 0 && y >= 0 && x < self.size[0] && y < self.size[1] {
                    let n = 2 * (y * self.size[0] + x) as usize;
                    (0..2).for_each(|k| out[k] += wx * wy * self.offsets[n + k]);
                }
            }
        }
        out.map(|n| n * self.amount)
    }
}

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
fn less(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

/// One use of a brush.
struct Stroke {
    brush: Brush,
    shape: Shape,
    /// The way back for each point of the grid.
    grid: Vec<P>,
    /// From 0 to 1, how much each point resists.
    frozen: Vec<f32>,
    radius: f32,
    hardness: f32,
    strength: f32,
    last: Option<P>,
    pressure: f32,
    reverse: bool,
    /// When the brush was last applied while it was held.
    since: Instant,
    changed: bool,
}

/// Smooth, from 1 in the middle to 0 at the edge.
fn falloff(distance: f32, hardness: f32) -> f32 {
    let t = ((1.0 - distance) / (1.0 - hardness).max(0.05)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth random directions, about one for each square of size 1.
fn stir(p: P) -> P {
    let corner = p.map(f32::floor);
    let ease = [0, 1].map(|k| {
        let t = p[k] - corner[k];
        t * t * (3.0 - 2.0 * t)
    });
    let mut out = [0.0; 2];
    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let mut h = (corner[0] as i32 + dx).wrapping_mul(374_761_393).wrapping_add((corner[1] as i32 + dy).wrapping_mul(668_265_263)) as u32;
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        let angle = (h ^ (h >> 16)) as f32 / u32::MAX as f32 * std::f32::consts::TAU;
        let weight = (if dx == 1 { ease[0] } else { 1.0 - ease[0] }) * (if dy == 1 { ease[1] } else { 1.0 - ease[1] });
        out = add(out, [angle.cos() * weight, angle.sin() * weight]);
    }
    out
}

impl Stroke {
    /// Brushes that go on while the pen is held still.
    fn flows(&self) -> bool {
        !matches!(self.brush, Brush::Push | Brush::PushLeft)
    }

    /// Goes from the last place to another one, in small steps.
    fn go(&mut self, to: P) {
        let from = self.last.replace(to).unwrap_or(to);
        let way = less(to, from);
        let length = way[0].hypot(way[1]);
        let steps = (length / (self.radius / 6.0).max(self.shape.cell / 4.0)).ceil().max(1.0);
        for i in 1..=steps as usize {
            let t = i as f32 / steps;
            let at = add(from, way.map(|n| n * t));
            // A stroke does something however quick it is.
            let time = if length > 0.0 { 0.02 * (length / steps) / (self.radius / 6.0) } else { 0.0 };
            self.dab(at, way.map(|n| n / steps), time);
        }
    }

    /// What was done by holding still since the last time.
    fn hold(&mut self) {
        let time = self.since.elapsed().as_secs_f32().min(0.1);
        self.since = Instant::now();
        if let Some(at) = self.last.filter(|_| self.flows()) {
            self.dab(at, [0.0; 2], time);
        }
    }

    /// Uses the brush once. `way` is where it is going, and `time` how long it
    /// is here, in seconds.
    fn dab(&mut self, at: P, way: P, time: f32) {
        let power = self.strength * self.pressure;
        let sign = if self.reverse { -1.0 } else { 1.0 };
        let [columns, rows] = self.shape.around(at, self.radius);
        let mut new = vec![];
        for y in rows {
            for x in columns.clone() {
                let i = y * self.shape.size[0] + x;
                let p = self.shape.point(x, y);
                let away = less(p, at);
                let full = falloff(away[0].hypot(away[1]) / self.radius, self.hardness);
                if full <= 0.0 {
                    continue;
                }
                let touch = full * power;
                match self.brush {
                    Brush::Freeze => self.frozen[i] = (self.frozen[i] + 12.0 * touch * time).min(1.0),
                    Brush::Thaw => self.frozen[i] = (self.frozen[i] - 12.0 * touch * time).max(0.0),
                    _ => {
                        let touch = touch * (1.0 - self.frozen[i]);
                        // The place whose picture comes here.
                        let from = match self.brush {
                            Brush::Push => way.map(|n| -n * touch),
                            Brush::PushLeft => [-way[1] * touch * sign, way[0] * touch * sign],
                            Brush::Twirl => {
                                let (sin, cos) = (-3.0 * sign * touch * time).sin_cos();
                                less([away[0] * cos - away[1] * sin, away[0] * sin + away[1] * cos], away)
                            }
                            Brush::Pinch | Brush::Punch => {
                                let sign = if self.brush == Brush::Pinch { sign } else { -sign };
                                away.map(|n| n * ((1.5 * sign * touch * time).exp() - 1.0))
                            }
                            Brush::Turbulence => stir(p.map(|n| n * 2.5 / self.radius)).map(|n| n * self.radius * touch * time),
                            _ => [0.0; 2],
                        };
                        let mut value = add(from, between(&self.shape, &self.grid, add(p, from)));
                        if self.brush == Brush::Restore {
                            value = value.map(|n| n * (-6.0 * touch * time).exp());
                        }
                        new.push((i, value));
                    }
                }
            }
        }
        // Afterwards, since every point goes by how the others were.
        new.into_iter().for_each(|(i, value)| self.grid[i] = value);
        self.changed = true;
    }

    fn is_mask(&self) -> bool {
        matches!(self.brush, Brush::Freeze | Brush::Thaw)
    }
    fn change(&self) -> NodeChange {
        if self.is_mask() {
            let none = self.frozen.iter().all(|n| *n <= 0.0);
            let list: Arc<[f32]> = if none { Arc::default() } else { self.frozen.clone().into() };
            NodeChange { lists: vec![(FROZEN.into(), list)], ..NodeChange::default() }
        } else {
            NodeChange { lists: vec![(WARP.into(), self.grid.as_flattened().into())], ..NodeChange::default() }
        }
    }
}

impl Gesture for Stroke {
    fn pen(&mut self, _eval: &Eval, pointer: &Pointer) {
        if pointer.action == Action::Release {
            return;
        }
        self.pressure = pointer.pressure.unwrap_or(1.0);
        self.reverse = pointer.shift;
        self.go(pointer.at);
    }
    fn preview(&mut self, _eval: &Eval) -> Preview {
        self.hold();
        let lines = if self.is_mask() { hatched(&self.shape, &self.frozen) } else { vec![] };
        Preview { change: Some(self.change()), lines, ..Preview::default() }
    }
    fn finish(self: Box<Self>, _eval: &Eval) -> Changes {
        if !self.changed {
            return Changes::none();
        }
        Changes { change: self.change(), label: Some(if self.is_mask() { "Freeze" } else { "Displace" }), ..Changes::none() }
    }
}

/// Lines over the area that is frozen.
fn hatched(shape: &Shape, frozen: &[f32]) -> Vec<Line> {
    let mut lines = vec![];
    for (y, row) in frozen.chunks(shape.size[0]).enumerate().filter(|(y, _)| y % 2 == 0) {
        let mut start = None;
        for x in 0..=row.len() {
            let on = row.get(x).is_some_and(|n| *n > 0.5);
            match start {
                None if on => start = Some(x),
                Some(from) if !on => {
                    lines.push(Line { points: vec![shape.point(from, y), shape.point(x - 1, y)], style: Style::Guide });
                    start = None;
                }
                _ => {}
            }
        }
    }
    lines
}

/// A saved list as points, or zeros.
fn points(list: &[f32], count: usize) -> Vec<P> {
    if list.len() == 2 * count { list.chunks(2).map(|c| [c[0], c[1]]).collect() } else { vec![[0.0; 2]; count] }
}
fn frozen(eval: &Eval, shape: &Shape) -> Vec<f32> {
    let list = eval.list(FROZEN);
    if list.len() == shape.count() { list.to_vec() } else { vec![0.0; shape.count()] }
}

impl NodeType for Displace {
    fn id(&self) -> &str {
        "core.displace"
    }
    fn label(&self) -> &str {
        "Displacement Brush"
    }
    fn group(&self) -> &str {
        "Deform"
    }
    fn role(&self) -> Role {
        Role::PerLayer
    }
    fn settings(&self) -> &[Setting] {
        const {
            &[
                Setting::list(WARP, "Displacement").hint("What the brushes did. With keyframes, the picture flows from one to the next"),
                Setting::slider("amount", "Amount", 100.0, 0.0, 200.0).hint("How much of the displacement shows, as a percentage. More than 100 exaggerates it"),
            ]
        }
    }
    fn starting(&self, page: P, _frame: i32) -> Vec<(&'static str, f32)> {
        vec![("width", page[0]), ("height", page[1])]
    }
    fn view_options(&self) -> &[ViewOption] {
        &[GRID]
    }

    fn tools(&self) -> &[Tool] {
        const { &{
            let mut out = [TOOLS[0].1; TOOLS.len()];
            let mut i = 1;
            while i < TOOLS.len() {
                out[i] = TOOLS[i].1;
                i += 1;
            }
            out
        } }
    }
    fn first_tool(&self, _eval: &Eval) -> Option<&'static str> {
        Some("push")
    }
    fn gesture(&self, eval: &Eval) -> Option<Box<dyn Gesture>> {
        let brush = TOOLS.iter().find(|t| Some(t.1.name) == eval.tool)?.0;
        let shape = Shape::of(eval);
        Some(Box::new(Stroke {
            brush,
            shape,
            grid: points(&eval.list(WARP), shape.count()),
            frozen: frozen(eval, &shape),
            // The size is that of the whole brush, on the picture.
            radius: (eval.tool_number("size", 200.0) * eval.scale / 2.0).max(shape.cell),
            hardness: eval.tool_number("hardness", 30.0) / 100.0,
            strength: eval.tool_number("strength", 60.0) / 100.0,
            last: None,
            pressure: 1.0,
            reverse: false,
            since: Instant::now(),
            changed: false,
        }))
    }

    fn overlay(&self, eval: &Eval) -> Overlay {
        let shape = Shape::of(eval);
        let mut lines = if eval.tool.is_some() { hatched(&shape, &frozen(eval, &shape)) } else { vec![] };
        if eval.shows(&GRID) {
            let values = self.evaluate(eval);
            let shown = |p: P| match self.to_output(&values, p) {
                MapResult::Point(p) => p,
                _ => p,
            };
            let [w, h] = shape.size;
            let line = |points: Vec<P>| Line { points: points.into_iter().map(shown).collect(), style: Style::Thin };
            lines.extend((MARGIN..h - MARGIN).step_by(4).map(|y| line((MARGIN..w - MARGIN).map(|x| shape.point(x, y)).collect())));
            lines.extend((MARGIN..w - MARGIN).step_by(4).map(|x| line((MARGIN..h - MARGIN).map(|y| shape.point(x, y)).collect())));
        }
        Overlay { lines, handles: vec![] }
    }

    fn fields(&self, eval: &Eval) -> Vec<Field> {
        let button = |id: &str, label: &str, hint: &str, enabled| Field {
            id: id.into(),
            label: label.into(),
            hint: hint.into(),
            kind: FieldKind::Button { enabled, warn: false },
        };
        vec![
            button("flat", "Restore all", "Take back the whole displacement. If it is animated, only on this frame", eval.list(WARP).iter().any(|n| *n != 0.0)),
            button("thaw", "Thaw all", "Free everything that is frozen", !eval.list(FROZEN).is_empty()),
        ]
    }
    fn field(&self, eval: &Eval, id: &str, input: &FieldInput) -> Changes {
        match (id, input) {
            ("flat", FieldInput::Pressed) => Changes::list(WARP, vec![0.0; 2 * Shape::of(eval).count()].into()),
            ("thaw", FieldInput::Pressed) => Changes::none().remove(FROZEN),
            _ => Changes::none(),
        }
    }

    fn params(&self) -> &[(&str, GpuType)] {
        &[("grid", GpuType::Vec4), ("size", GpuType::Vec2), ("offsets", GpuType::Numbers)]
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let shape = Shape::of(eval);
        let amount = eval.number("amount", 100.0) / 100.0;
        let list = eval.list(WARP);
        let list = if list.len() == 2 * shape.count() && amount != 0.0 { list } else { Arc::default() };
        vec![GpuValue::Vec4([shape.corner, shape.cell, amount, 0.0]), GpuValue::Vec2(shape.size.map(|n| n as f32)), GpuValue::Numbers(list)]
    }
    fn area(&self, values: &[GpuValue], input: Area) -> Area {
        let most = |w: Warp| w.offsets.iter().fold(0.0, |most: f32, n| most.max(n.abs())) * w.amount.abs();
        input.grown(Warp::of(values).map_or(0.0, most))
    }
    fn to_input(&self, values: &[GpuValue], point: P) -> MapResult {
        MapResult::Point(Warp::of(values).map_or(point, |w| add(point, w.at(point))))
    }
    fn to_output(&self, values: &[GpuValue], point: P) -> MapResult {
        let Some(warp) = Warp::of(values) else { return MapResult::Point(point) };
        // There is no formula for the way back, so this gets closer step by step.
        let mut p = point;
        for _ in 0..40 {
            let miss = less(add(p, warp.at(p)), point);
            if miss[0].hypot(miss[1]) < 0.01 {
                break;
            }
            p = less(p, miss.map(|n| n * 0.7));
        }
        let miss = less(add(p, warp.at(p)), point);
        if miss[0].hypot(miss[1]) < 1.0 { MapResult::Point(p) } else { MapResult::Outside }
    }
    fn kernel(&self) -> &str {
        "
fn weights(t: f32) -> vec3f {
    return vec3f(0.5 * (0.5 - t) * (0.5 - t), 0.75 - t * t, 0.5 * (0.5 + t) * (0.5 + t));
}
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    if (params.offsets.count == 0u) { return input_image(p, ctx); }
    let place = (p - params.grid.x) / params.grid.y;
    let middle = floor(place + 0.5);
    if (any(middle < vec2f(-1.0)) || any(middle > params.size)) { return input_image(p, ctx); }
    let x = weights(place.x - middle.x);
    let y = weights(place.y - middle.y);
    let size = vec2i(params.size);
    var moved = vec2f(0.0);
    for (var j = 0; j < 3; j++) {
        for (var i = 0; i < 3; i++) {
            let at = vec2i(middle) + vec2i(i - 1, j - 1);
            if (all(at >= vec2i(0)) && all(at < size)) {
                moved += x[i] * y[j] * point_at(params.offsets, u32(at.y * size.x + at.x));
            }
        }
    }
    return input_image(p + moved * params.grid.z, ctx);
}"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Registry;
    use studio_model::{Effect, Id, Node};

    fn stroke(brush: Brush) -> Stroke {
        let shape = Shape { corner: -40.0, cell: 10.0, size: [109, 69] };
        let (grid, frozen) = (vec![[0.0; 2]; shape.count()], vec![0.0; shape.count()]);
        Stroke { brush, shape, grid, frozen, radius: 100.0, hardness: 0.3, strength: 1.0, last: None, pressure: 1.0, reverse: false, since: Instant::now(), changed: false }
    }
    fn drawn(mut stroke: Stroke, path: &[P]) -> Stroke {
        path.iter().for_each(|p| stroke.go(*p));
        stroke
    }
    fn at(stroke: &Stroke, p: P) -> P {
        between(&stroke.shape, &stroke.grid, p)
    }

    #[test]
    fn pushing_moves_what_is_under_the_brush_along() {
        let s = drawn(stroke(Brush::Push), &[[300.0, 300.0], [360.0, 300.0]]);
        // What shows at the end of the stroke came from where it started.
        let [x, y] = at(&s, [360.0, 300.0]);
        assert!((-60.1..-45.0).contains(&x) && y.abs() < 0.01, "{x} {y}");
        // Nothing past the brush moves.
        assert_eq!([at(&s, [360.0, 420.0]), at(&s, [180.0, 300.0])], [[0.0; 2]; 2]);
        // The same in many small steps, as a slow pen does.
        let slow: Vec<P> = (0..=60).map(|i| [300.0 + i as f32, 300.0]).collect();
        let slow = at(&drawn(stroke(Brush::Push), &slow), [360.0, 300.0]);
        assert!((slow[0] - x).abs() < 6.0, "{slow:?} {x}");
        // To the left of a stroke that goes right is up, so this comes from below.
        let left = at(&drawn(stroke(Brush::PushLeft), &[[300.0, 300.0], [360.0, 300.0]]), [330.0, 300.0]);
        assert!(left[1] > 10.0 && left[0].abs() < 1.0, "{left:?}");
    }

    #[test]
    fn brushes_that_flow_work_without_moving() {
        let held = |brush, reverse| {
            let mut s = Stroke { reverse, ..stroke(brush) };
            (0..10).for_each(|_| s.dab([300.0, 300.0], [0.0; 2], 0.05));
            at(&s, [340.0, 300.0])
        };
        // Pulling together shows what was further out, and growing what was further in.
        assert!(held(Brush::Pinch, false)[0] > 5.0 && held(Brush::Punch, false)[0] < -5.0);
        assert_eq!(held(Brush::Pinch, true), held(Brush::Punch, false));
        // Clockwise, what is on the right came from above.
        assert!(held(Brush::Twirl, false)[1] < -5.0 && held(Brush::Twirl, true)[1] > 5.0);
        assert!(held(Brush::Turbulence, false) != [0.0; 2]);
    }

    #[test]
    fn frozen_parts_stay_and_restoring_takes_changes_back() {
        let ice = drawn(stroke(Brush::Freeze), &[[300.0, 300.0], [301.0, 300.0]]);
        let mut ice = Stroke { brush: Brush::Freeze, ..ice };
        (0..10).for_each(|_| ice.dab([300.0, 300.0], [0.0; 2], 0.1));
        let pushed = drawn(Stroke { frozen: ice.frozen.clone(), ..stroke(Brush::Push) }, &[[250.0, 300.0], [350.0, 300.0]]);
        assert_eq!(at(&pushed, [300.0, 300.0]), [0.0; 2]);
        assert!(!hatched(&ice.shape, &ice.frozen).is_empty());

        let mut s = Stroke { brush: Brush::Restore, ..drawn(stroke(Brush::Push), &[[300.0, 300.0], [360.0, 300.0]]) };
        let before = at(&s, [350.0, 300.0])[0];
        s.dab([350.0, 300.0], [0.0; 2], 0.1);
        let some = at(&s, [350.0, 300.0])[0];
        (0..40).for_each(|_| s.dab([350.0, 300.0], [0.0; 2], 0.1));
        assert!(before < some && some < 0.0 && at(&s, [350.0, 300.0])[0] > -0.01);
    }

    #[test]
    fn points_go_through_the_grid_and_back() {
        let registry = Registry::builtin();
        let mut node = Node::new("core.displace");
        let s = {
            let id = Id::new("n");
            let effect = Effect { id: &id, node: &node, frame: 0, looped: None, cel: None, layer: None, now: 0 };
            let (_, eval) = registry.eval(&effect).unwrap();
            let shape = Shape::of(&eval);
            assert_eq!(shape.size, [137, 81]);
            let s = Stroke { shape, grid: vec![[0.0; 2]; shape.count()], frozen: vec![0.0; shape.count()], ..stroke(Brush::Push) };
            drawn(s, &[[300.0, 300.0], [340.0, 320.0]])
        };
        node.params.push((WARP.into(), studio_model::write_list(s.grid.as_flattened())));
        let id = Id::new("n");
        let effect = Effect { id: &id, node: &node, frame: 0, looped: None, cel: None, layer: None, now: 0 };
        let (kind, eval) = registry.eval(&effect).unwrap();
        let values = kind.evaluate(&eval);
        for p in [[300.0, 300.0], [350.0, 310.0], [0.0, 0.0], [5000.0, 10.0]] {
            let MapResult::Point(q) = kind.to_output(&values, p) else { panic!() };
            let MapResult::Point(back) = kind.to_input(&values, q) else { panic!() };
            assert!((back[0] - p[0]).hypot(back[1] - p[1]) < 0.1, "{p:?} {q:?} {back:?}");
        }
        assert_ne!(kind.to_output(&values, [320.0, 310.0]), MapResult::Point([320.0, 310.0]));
    }
}
