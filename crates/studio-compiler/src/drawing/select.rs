//! Selects strokes by drawing around them. What is selected is a setting of the
//! tool, so it belongs to the user and not to the scene, and undo leaves it alone.

use super::NO_ART;
use super::restyle::{nearest, path};
use super::stroke::On;
use crate::node::{Changes, Eval, Field, FieldKind, Gesture, Line, Pointer, Preview, Style};
use studio_model::json::Value;
use studio_model::{Art, Stroke};

pub const SELECT: &str = "select";
/// The IDs of the strokes. Ones that aren't on this drawing don't count.
const SELECTED: &str = "selected";
pub const REACH: [&str; 3] = ["Mostly inside", "Touched", "Completely inside"];

type P = [f32; 2];

/// Which strokes are selected.
fn chosen(on: On, eval: &Eval) -> Vec<bool> {
    let saved = eval.tool_values().iter().find(|(key, _)| key == SELECTED).and_then(|(_, v)| v.as_array().ok()).unwrap_or_default();
    on.here(eval).iter().map(|s| saved.iter().any(|id| id.as_str().is_ok_and(|id| id == s.id.as_str()))).collect()
}

/// The strokes that a command is for, and the ones that it leaves alone. Without
/// a selection, or with another tool, it is for all of them.
pub fn parted(on: On, eval: &Eval) -> (Vec<Stroke>, Vec<Stroke>) {
    let strokes = on.here(eval);
    let chosen = if eval.tool == Some(SELECT) { chosen(on, eval) } else { vec![] };
    if !chosen.contains(&true) {
        return (strokes.to_vec(), vec![]);
    }
    let (yes, no): (Vec<_>, Vec<_>) = strokes.iter().zip(chosen).partition(|s| s.1);
    let only = |all: Vec<(&Stroke, bool)>| all.into_iter().map(|s| s.0.clone()).collect();
    (only(yes), only(no))
}

/// Lines along the selected strokes.
pub fn lines(on: On, eval: &Eval) -> Vec<Line> {
    let strokes = on.here(eval).iter().zip(chosen(on, eval)).filter(|s| s.1);
    strokes.map(|(stroke, _)| {
        let mut points = path(stroke);
        if let [[x, y]] = points[..] {
            // A dot has no length to show.
            let r = 3.0 * eval.unit;
            points = vec![[x - r, y], [x, y - r], [x + r, y], [x, y + r], [x - r, y]];
        }
        Line { points, style: Style::Main }
    }).collect()
}

const SPLIT: &str = "split";
const DELETE: &str = "delete";

pub fn fields(on: On, eval: &Eval) -> Vec<Field> {
    if eval.tool != Some(SELECT) || eval.art().is_none() {
        return vec![];
    }
    let count = chosen(on, eval).into_iter().filter(|c| *c).count();
    let button = |id: &str, label: &str, hint: &str| {
        Field { id: id.into(), label: label.into(), hint: hint.into(), kind: FieldKind::Button { enabled: count > 0, warn: false } }
    };
    let label = match count {
        0 => "Nothing selected".into(),
        1 => "1 stroke".into(),
        n => format!("{n} strokes"),
    };
    vec![
        Field { id: "count".into(), label, hint: "Draw around strokes, or click one".into(), kind: FieldKind::Note },
        button(SPLIT, "New drawing from selection", "Cut the selected strokes out of this drawing, and put them on a new drawing on a layer of its own, just in front"),
        button(DELETE, "Delete", "Delete the selected strokes (Delete)"),
    ]
}

pub fn field(on: On, eval: &Eval, id: &str) -> Changes {
    if !chosen(on, eval).contains(&true) {
        return Changes::say("Select strokes first");
    }
    let (taken, left) = parted(on, eval);
    let Some(art) = on.with(eval, left) else { return Changes::say(NO_ART) };
    match id {
        SPLIT => Changes { new_layer: Some(on.only(taken)), ..Changes::draw("New drawing from selection", art) },
        DELETE => Changes::draw("Delete strokes", art),
        _ => Changes::none(),
    }
}

/// A closed line around strokes that is being drawn.
pub struct Lasso {
    on: On,
    reach: usize,
    points: Vec<P>,
    /// Shift adds to what is selected, and Ctrl takes away from it.
    add: bool,
    remove: bool,
}

fn less(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn cross(a: P, b: P) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

/// How often a closed line goes around a point. Where it overlaps itself is still
/// inside.
fn is_inside(around: &[P], p: P) -> bool {
    let mut turns = 0;
    for (i, a) in around.iter().enumerate() {
        let b = around[(i + 1) % around.len()];
        let side = cross(less(b, *a), less(p, *a));
        if a[1] <= p[1] && b[1] > p[1] && side > 0.0 {
            turns += 1;
        } else if a[1] > p[1] && b[1] <= p[1] && side < 0.0 {
            turns -= 1;
        }
    }
    turns != 0
}

fn crosses(a: P, b: P, c: P, d: P) -> bool {
    let (ab, cd) = (less(b, a), less(d, c));
    cross(ab, less(c, a)) * cross(ab, less(d, a)) <= 0.0 && cross(cd, less(a, c)) * cross(cd, less(b, c)) <= 0.0 && cross(ab, cd) != 0.0
}

/// Whether a closed line selects a stroke, by the middle of it.
fn takes(around: &[P], stroke: &Stroke, reach: usize) -> bool {
    let path = path(stroke);
    let bounds = |points: &[P]| points.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, [x, y]| [b[0].min(*x), b[1].min(*y), b[2].max(*x), b[3].max(*y)]);
    let (a, b) = (bounds(around), bounds(&path));
    if a[0] > b[2] || b[0] > a[2] || a[1] > b[3] || b[1] > a[3] {
        return false;
    }
    let long = |w: &[P]| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
    let whole: f32 = path.windows(2).map(long).sum();
    if whole <= 0.0 {
        return path.first().is_some_and(|p| is_inside(around, *p));
    }
    let cut = |w: &[P]| (0..around.len()).any(|i| crosses(w[0], w[1], around[i], around[(i + 1) % around.len()]));
    match reach {
        1 => is_inside(around, path[0]) || path.windows(2).any(cut),
        2 => is_inside(around, path[0]) && !path.windows(2).any(cut),
        _ => {
            let within = |w: &&[P]| is_inside(around, [0, 1].map(|k| (w[0][k] + w[1][k]) / 2.0));
            path.windows(2).filter(within).map(long).sum::<f32>() >= whole / 2.0
        }
    }
}

impl Lasso {
    pub fn new(on: On, eval: &Eval) -> Lasso {
        Lasso { on, reach: eval.tool_choice("within", &REACH), points: vec![], add: false, remove: false }
    }
}

impl Gesture for Lasso {
    fn pen(&mut self, eval: &Eval, pointer: &Pointer) {
        (self.add, self.remove) = (pointer.shift, pointer.ctrl);
        // Closer together than can be seen, they only take time.
        if self.points.last().is_none_or(|p| (pointer.at[0] - p[0]).hypot(pointer.at[1] - p[1]) > eval.unit) {
            self.points.push(pointer.at);
        }
    }
    fn preview(&mut self, _eval: &Eval) -> Preview {
        let points = self.points.iter().chain(self.points.first()).copied().collect();
        Preview { lines: vec![Line { points, style: Style::Dashed }], ..Preview::default() }
    }
    fn finish(self: Box<Self>, eval: &Eval) -> Changes {
        if eval.art().is_none() {
            return Changes::say(NO_ART);
        }
        let strokes = self.on.here(eval);
        let Some(first) = self.points.first() else { return Changes::none() };
        let far = self.points.iter().map(|p| (p[0] - first[0]).hypot(p[1] - first[1])).fold(0.0, f32::max);
        let found: Vec<bool> = if far < 4.0 * eval.unit {
            let near = nearest(strokes, *first, 6.0 * eval.unit);
            (0..strokes.len()).map(|i| Some(i) == near).collect()
        } else {
            strokes.iter().map(|s| takes(&self.points, s, self.reach)).collect()
        };
        let now = chosen(self.on, eval).into_iter().zip(found).map(|(was, found)| match (self.remove, self.add) {
            (true, _) => was && !found,
            (_, true) => was || found,
            _ => found,
        });
        let ids = strokes.iter().zip(now).filter(|s| s.1).map(|(s, _)| Value::text(s.id.as_str())).collect();
        Changes { settings: vec![(SELECTED.into(), Value::Array(ids))], ..Changes::none() }
    }
}

impl On {
    /// Art with nothing but these strokes.
    pub fn only(self, strokes: Vec<Stroke>) -> Art {
        match self {
            On::Strokes => Art { strokes, ..Art::default() },
            On::Sketch => Art { sketches: strokes, ..Art::default() },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Id, PathPoint, StrokePoint};

    fn stroke(points: &[P]) -> Stroke {
        let point = |p: &P| StrokePoint { path: PathPoint { position: *p, ..Default::default() }, width: 4.0 };
        Stroke { id: Id::new("s"), color: crate::pickers::wheel([0.0; 4]), points: points.iter().map(point).collect(), pencil: None, brush: vec![], extra: vec![] }
    }

    #[test]
    fn a_lasso_takes_strokes_by_how_much_is_inside() {
        let square = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]];
        let all = |points: &[P]| [0, 1, 2].map(|reach| takes(&square, &stroke(points), reach));
        // Mostly inside, touched, and completely inside.
        assert_eq!(all(&[[10.0, 50.0], [90.0, 50.0]]), [true, true, true]);
        assert_eq!(all(&[[10.0, 50.0], [130.0, 50.0]]), [true, true, false]);
        assert_eq!(all(&[[80.0, 50.0], [300.0, 50.0]]), [false, true, false]);
        // It only passes through.
        assert_eq!(all(&[[-500.0, 50.0], [600.0, 50.0]]), [false, true, false]);
        assert_eq!(all(&[[200.0, 50.0], [300.0, 50.0]]), [false; 3]);
        // Its bounds are around the corner, but it isn't.
        assert_eq!(all(&[[90.0, -50.0], [150.0, 10.0]]), [false; 3]);
        assert_eq!((all(&[[50.0, 50.0]]), all(&[[150.0, 50.0]])), ([true; 3], [false; 3]));
        // The way around doesn't matter, and neither does going around twice.
        let mut other = square.to_vec();
        other.reverse();
        assert!(is_inside(&other, [50.0, 50.0]) && is_inside(&[square, square].concat(), [50.0, 50.0]));
    }
}
