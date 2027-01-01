//! Nodes that show each point of their input somewhere else, by a formula. The
//! shader and the program use the same one, so that tools, handles and pegs
//! work through the node.

use crate::affine;
use crate::{
    Area, Changes, Description, Drag, Eval, GpuType, GpuValue, Handle, Interact, Line, Look, MapResult, NodeType, Overlay, Role, Setting, Socket, Style, ValueType,
};
use studio_model::MATTE;

pub type P = [f32; 2];

/// Something to drag: the two settings that have its place, and what it does.
pub type Spot = ([&'static str; 2], P, &'static str);

pub struct Warp {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    /// What it does, in a sentence.
    pub about: &'static str,
    pub settings: &'static [Setting],
    /// Numbers that belong to handles, which get one keyframe button together.
    pub points: fn(&Eval) -> Vec<(&'static str, f32)>,
    pub starting: fn(P) -> Vec<(&'static str, f32)>,
    pub spots: fn(&Eval) -> Vec<Spot>,
    pub look: Look,
    pub lines: fn(&Eval) -> Vec<Line>,
    pub params: &'static [(&'static str, GpuType)],
    pub evaluate: fn(&Eval) -> Vec<GpuValue>,
    /// These get the values as plain numbers, one after the other.
    pub area: fn(&[f32], Area) -> Area,
    pub to_input: fn(&[f32], P) -> MapResult,
    pub to_output: fn(&[f32], P) -> MapResult,
    pub kernel: &'static str,
    /// The name of the second picture, if it has one.
    pub matte: Option<Socket>,
}

pub const WARP: Warp = Warp {
    id: "",
    label: "",
    group: "Distort",
    about: "",
    settings: &[],
    points: |_| vec![],
    starting: |_| vec![],
    spots: |_| vec![],
    look: Look::Move,
    lines: |_| vec![],
    params: &[],
    evaluate: |_| vec![],
    area: |_, input| if input.is_empty() { input } else { Area::EVERYWHERE },
    to_input: |_, _| MapResult::Unsupported,
    to_output: |_, _| MapResult::Unsupported,
    kernel: "",
    matte: None,
};

/// The second picture, as `Warp::matte`.
pub const fn matte(label: &'static str) -> Option<Socket> {
    Some(Socket::new(MATTE, label, ValueType::Image))
}

pub const X: Setting = Setting::number("x", "Middle X", 960.0, 1.0);
pub const Y: Setting = Setting::number("y", "Middle Y", 540.0, 1.0);

pub fn middle(page: P) -> Vec<(&'static str, f32)> {
    vec![("x", page[0] / 2.0), ("y", page[1] / 2.0)]
}
pub fn center(eval: &Eval) -> P {
    [eval.number("x", 960.0), eval.number("y", 540.0)]
}
pub fn center_spot(eval: &Eval) -> Vec<Spot> {
    vec![(["x", "y"], center(eval), "Move the middle")]
}
/// The size of the page that the node was made on.
pub fn page(eval: &Eval) -> P {
    [("width", 1920.0), ("height", 1080.0)].map(|(name, page)| eval.number(name, page).clamp(1.0, 1e5))
}
pub fn with_page(page: P, mut more: Vec<(&'static str, f32)>) -> Vec<(&'static str, f32)> {
    more.extend([("width", page[0]), ("height", page[1])]);
    more
}

pub fn circle(at: P, radius: f32) -> Line {
    let points = (0..=72).map(|i| (i as f32 * 5.0).to_radians().sin_cos()).map(|(s, c)| [at[0] + radius * c, at[1] + radius * s]).collect();
    Line { points, style: Style::Main }
}
pub fn outline(corners: [P; 4]) -> Line {
    Line { points: corners.into_iter().chain([corners[0]]).collect(), style: Style::Main }
}

/// Finds the way back for a formula that doesn't move things far, by getting
/// closer step by step.
pub fn search(point: P, map: impl Fn(P) -> P) -> MapResult {
    let miss = |p: P| {
        let q = map(p);
        [q[0] - point[0], q[1] - point[1]]
    };
    let mut p = point;
    for _ in 0..80 {
        let m = miss(p);
        if m[0].hypot(m[1]) < 0.005 {
            break;
        }
        p = [0, 1].map(|k| p[k] - 0.6 * m[k]);
    }
    let m = miss(p);
    if m[0].hypot(m[1]) < 0.5 { MapResult::Point(p) } else { MapResult::Outside }
}

pub fn numbers(values: &[GpuValue]) -> Vec<f32> {
    let one = |v: &GpuValue| match v {
        GpuValue::Float(n) => vec![*n],
        GpuValue::Vec2(n) => n.to_vec(),
        GpuValue::Vec4(n) => n.to_vec(),
        _ => vec![],
    };
    values.iter().flat_map(one).collect()
}

/// For nodes that move, turn and scale. The numbers are those of `affine::PARAMS`.
pub const AFFINE: Warp = Warp {
    group: "Transform",
    params: affine::PARAMS,
    area: |v, input| affine::area(&as_affine(v), input),
    to_input: |v, p| affine::to_input(&as_affine(v), p),
    to_output: |v, p| affine::to_output(&as_affine(v), p),
    kernel: affine::KERNEL,
    ..WARP
};
fn as_affine(v: &[f32]) -> Vec<GpuValue> {
    vec![GpuValue::Vec4([v[0], v[1], v[2], v[3]]), GpuValue::Vec2([v[4], v[5]]), GpuValue::Vec2([v[6], v[7]]), GpuValue::Float(v[8])]
}

impl NodeType for Warp {
    fn describe(&self) -> Description {
        Description {
            label: self.label.into(),
            group: self.group.into(),
            about: self.about.into(),
            settings: self.settings.into(),
            inputs: self.matte.into_iter().collect(),
            params: self.params.into(),
            kernel: self.kernel.into(),
            ..Description::new(self.id, Role::PerLayer)
        }
    }
    fn more_numbers(&self, eval: &Eval) -> Vec<(String, f32)> {
        (self.points)(eval).into_iter().map(|(name, n)| (name.into(), n)).collect()
    }
    fn starting(&self, page: P, _frame: i32) -> Vec<(&'static str, f32)> {
        (self.starting)(page)
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        (self.evaluate)(eval)
    }
    fn area(&self, values: &[GpuValue], input: Area) -> Area {
        (self.area)(&numbers(values), input)
    }
    fn to_input(&self, values: &[GpuValue], point: P) -> MapResult {
        (self.to_input)(&numbers(values), point)
    }
    fn to_output(&self, values: &[GpuValue], point: P) -> MapResult {
        (self.to_output)(&numbers(values), point)
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for Warp {
    fn overlay(&self, eval: &Eval) -> Overlay {
        let spots = (self.spots)(eval).into_iter().enumerate();
        Overlay { lines: (self.lines)(eval), handles: spots.map(|(i, (_, at, label))| Handle::new(i, at, self.look, label)).collect() }
    }
    fn drag(&self, eval: &Eval, drag: &Drag) -> Changes {
        let spot = (self.spots)(eval).into_iter().nth(drag.handle);
        spot.map_or(Changes::none(), |(names, ..)| Changes::numbers(names.into_iter().zip(drag.to)))
    }
}
