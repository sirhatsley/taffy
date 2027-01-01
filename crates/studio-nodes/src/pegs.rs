//! Nodes that use pegs: getting one's place, and following it in different ways.
//!
//! What follows a peg stays where it was drawn on the *rest* frame, and moves
//! from there as the peg does. So something is attached by adding the node on a
//! frame where it is in the right place.

use studio_api::{Follow, Description, Interact};
use studio_api::affine;
use studio_api::Area;
use studio_api::node::{
    Changes, Data, Eval, Field, FieldInput, FieldKind, GpuValue, Line, MapResult, NodeType, Overlay, PegValue, Role, Setting,
    Socket, Style, ValueType,
};

pub fn all() -> Vec<Box<dyn NodeType>> {
    vec![Box::new(GetPeg), Box::new(FollowPeg), Box::new(Spring), Box::new(TwoPoints)]
}

pub(crate) const REST: Setting = Setting::count("rest", "Rest frame", 1.0, 1.0, 100_000.0)
    .hint("On this frame, everything stays where it was drawn. On other frames it moves with the peg from there");
const ACTIVE: Setting = Setting::slider("active", "Active", 100.0, 0.0, 100.0).hint("How much this does, as a percentage");

/// Frames count from 1 for the user, and from 0 everywhere else.
pub(crate) fn rest_frame(eval: &Eval) -> i32 {
    eval.number("rest", 1.0).round() as i32 - 1
}
pub(crate) fn rest_field(eval: &Eval) -> Vec<Field> {
    let here = rest_frame(eval) == eval.frame;
    vec![Field {
        id: "rest".into(),
        label: "Rest here".into(),
        hint: "Attach things as they are on this frame".into(),
        kind: FieldKind::Button { enabled: !here, warn: false },
    }]
}
pub(crate) fn set_rest(eval: &Eval, id: &str, input: &FieldInput) -> Changes {
    if id == "rest" && *input == FieldInput::Pressed { Changes::numbers([("rest", (eval.frame + 1) as f32)]) } else { Changes::none() }
}
/// From 0 to 1.
fn active(eval: &Eval) -> f32 {
    (eval.number("active", 100.0) / 100.0).clamp(0.0, 1.0)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
/// The difference between two angles, the short way round.
fn turn(from: f32, to: f32) -> f32 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

/// Moves something that was attached to a peg at `rest` to where the peg is now.
fn moved(rest: PegValue, now: PegValue) -> Vec<GpuValue> {
    affine::turned(now.angle - rest.angle, now.scale / rest.scale, rest.at, now.at)
}
fn still() -> Vec<GpuValue> {
    affine::turned(0.0, 1.0, [0.0; 2], [0.0; 2])
}

/// The parts that all nodes here that move their input have in common.
macro_rules! moves_its_input {
    () => {
        fn starting(&self, _page: [f32; 2], frame: i32) -> Vec<(&'static str, f32)> {
            vec![("rest", (frame + 1) as f32)]
        }
        fn area(&self, values: &[GpuValue], input: Area) -> Area {
            affine::area(values, input)
        }
        fn to_input(&self, values: &[GpuValue], point: [f32; 2]) -> MapResult {
            affine::to_input(values, point)
        }
        fn to_output(&self, values: &[GpuValue], point: [f32; 2]) -> MapResult {
            affine::to_output(values, point)
        }
    };
}

/// Gives the place of any layer's peg to other nodes.
struct GetPeg;

impl NodeType for GetPeg {
    fn describe(&self) -> Description {
        Description {
            label: "Get Peg".into(),
            group: "Pegs".into(),
            about: "Gives the place of a drawing's peg to other nodes".into(),
            inputs: const { &[Socket::new("from", "Seen from", ValueType::Image)] }.into(),
            outputs: {
                use ValueType::{Number, Peg, Point};
                const {
                    &[
                        Socket::new("peg", "Peg", Peg),
                        Socket::new("position", "Position", Point),
                        Socket::new("x", "X", Number),
                        Socket::new("y", "Y", Number),
                        Socket::new("angle", "Angle", Number),
                        Socket::new("scale", "Scale", Number),
                    ]
                }
            }.into(),
            settings: const {
                &[Setting::peg("peg", "Peg")
                    .seen_from("from")
                    .hint("Where the peg shows in the finished picture. Connect a picture here to choose from the pegs in it, and get the place at that point")]
            }.into(),
            ..Description::new("core.getPeg", Role::Value)
        }
    }
    fn output(&self, eval: &Eval, name: &str) -> Option<Data> {
        let peg = eval.peg("peg")?;
        Some(match name {
            "peg" => Data::Peg(peg),
            "position" => Data::Point(peg.at),
            "x" => Data::Number(peg.at[0]),
            "y" => Data::Number(peg.at[1]),
            "angle" => Data::Number(peg.angle),
            "scale" => Data::Number(peg.scale),
            _ => return None,
        })
    }
}

/// Moves, turns and scales its input together with a peg.
struct FollowPeg;

impl NodeType for FollowPeg {
    fn describe(&self) -> Description {
        Description {
            label: "Follow Peg".into(),
            follows: Some(Follow { label: "Follow a peg", pegs: &[("peg", "Which peg?")] }),
            about: "Moves, turns and scales together with a peg".into(),
            group: "Pegs".into(),
            settings: const {
                &[
                    Setting::peg("peg", "Peg"),
                    REST,
                    ACTIVE,
                    Setting::switch("position", "Position", true),
                    Setting::switch("rotation", "Rotation", true),
                    Setting::switch("scale", "Scale", true),
                ]
            }.into(),
            params: affine::PARAMS.into(),
            kernel: affine::KERNEL.into(),
            ..Description::new(studio_model::commands::FOLLOW_PEG, Role::PerLayer)
        }
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let Some((rest, now)) = eval.peg_on("peg", rest_frame(eval)).zip(eval.peg("peg")) else { return still() };
        let share = |name| if eval.switch(name, true) { active(eval) } else { 0.0 };
        let place = share("position");
        let now = PegValue {
            at: [0, 1].map(|k| mix(rest.at[k], now.at[k], place)),
            angle: rest.angle + turn(rest.angle, now.angle) * share("rotation"),
            scale: mix(rest.scale, now.scale, share("scale")),
        };
        moved(rest, now)
    }
    moves_its_input!();
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for FollowPeg {
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        rest_field(eval)
    }
    fn field(&self, eval: &Eval, id: &str, input: &FieldInput) -> Changes {
        set_rest(eval, id, input)
    }
}

/// Follows a peg like something on a spring: it starts late, goes too far, and
/// comes to rest. Harmony calls this a dynamic spring.
struct Spring;

/// A peg as numbers that can be added up. The scale is a logarithm, so that it
/// never becomes negative.
type State = [f32; 4];

fn state(peg: PegValue) -> State {
    [peg.at[0], peg.at[1], peg.angle, peg.scale.max(1e-4).ln()]
}
fn peg([x, y, angle, scale]: State) -> PegValue {
    PegValue { at: [x, y], angle, scale: scale.exp() }
}

impl Spring {
    /// Where the spring is now. It is worked out from the first frame of the
    /// scene each time, so it is the same however the animator gets here.
    fn now(&self, eval: &Eval) -> Option<PegValue> {
        // What it is pulled to, where it is, and how fast it goes.
        let mut all: Option<(State, State, State)> = None;
        let frames = 0..=eval.frame.max(0);
        let pulls = eval.numbers_on("tension", 20.0, frames.clone()).into_iter().zip(eval.numbers_on("inertia", 75.0, frames.clone()));
        for (next, (tension, inertia)) in eval.pegs_on("peg", frames).into_iter().zip(pulls) {
            let next = next.map(state);
            let Some((goal, at, speed)) = &mut all else {
                all = next.map(|n| (n, n, [0.0; 4]));
                continue;
            };
            if let Some(next) = next {
                let angle = goal[2] + turn(goal[2], next[2]);
                *goal = next;
                goal[2] = angle;
            }
            let tension = (tension / 100.0).clamp(0.0, 1.0);
            let inertia = (inertia / 100.0).clamp(0.0, 0.99);
            for k in 0..4 {
                speed[k] = speed[k] * inertia + (goal[k] - at[k]) * tension;
                at[k] += speed[k];
            }
        }
        let (goal, at, _) = all?;
        Some(peg(std::array::from_fn(|k| mix(goal[k], at[k], active(eval)))))
    }
}

impl NodeType for Spring {
    fn describe(&self) -> Description {
        Description {
            label: "Spring Constraint".into(),
            follows: Some(Follow { label: "Follow a peg on a spring", pegs: &[("peg", "Which peg?")] }),
            group: "Constraints".into(),
            about: "Follows a peg late, goes too far, and settles".into(),
            outputs: const { &[Socket::new("springy", "Peg", ValueType::Peg)] }.into(),
            settings: const {
                &[
                    Setting::peg("peg", "Peg"),
                    REST,
                    Setting::slider("tension", "Tension", 20.0, 0.0, 100.0).hint("How hard the spring pulls towards the peg"),
                    Setting::slider("inertia", "Inertia", 75.0, 0.0, 99.0).hint("How much of its speed it keeps. More makes it swing for longer"),
                    ACTIVE,
                ]
            }.into(),
            params: affine::PARAMS.into(),
            kernel: affine::KERNEL.into(),
            ..Description::new("core.spring", Role::PerLayer)
        }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        self.now(eval).map(Data::Peg)
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let rest = eval.peg_on("peg", rest_frame(eval));
        rest.zip(self.now(eval)).map_or_else(still, |(rest, now)| moved(rest, now))
    }
    moves_its_input!();
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for Spring {
    fn overlay(&self, eval: &Eval) -> Overlay {
        let lines = eval.peg("peg").zip(self.now(eval)).map(|(from, to)| Line { points: vec![from.at, to.at], style: Style::Main });
        Overlay { lines: lines.into_iter().collect(), handles: vec![] }
    }
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        rest_field(eval)
    }
    fn field(&self, eval: &Eval, id: &str, input: &FieldInput) -> Changes {
        set_rest(eval, id, input)
    }
}

/// Holds its input between two pegs: it moves, turns and stretches so that both
/// ends stay on their peg.
struct TwoPoints;

impl NodeType for TwoPoints {
    fn describe(&self) -> Description {
        Description {
            label: "Two-Point Constraint".into(),
            follows: Some(Follow { label: "Stretch between two pegs", pegs: &[("first", "The first peg?"), ("second", "The second peg?")] }),
            group: "Constraints".into(),
            about: "Stretches between two pegs".into(),
            settings: const {
                &[
                    Setting::peg("first", "First peg"),
                    Setting::peg("second", "Second peg"),
                    REST,
                    Setting::slider("volume", "Volume", 100.0, 0.0, 100.0)
                        .hint("How much it gets thinner when it is stretched, and thicker when it is squashed"),
                    ACTIVE,
                ]
            }.into(),
            params: affine::PARAMS.into(),
            kernel: affine::KERNEL.into(),
            ..Description::new("core.twoPoints", Role::PerLayer)
        }
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let ends = |frame| Some([eval.peg_on("first", frame)?.at, eval.peg_on("second", frame)?.at]);
        let Some((rest, now)) = ends(rest_frame(eval)).zip(ends(eval.frame)) else { return still() };
        let t = active(eval);
        let now: [[f32; 2]; 2] = std::array::from_fn(|i| std::array::from_fn(|k| mix(rest[i][k], now[i][k], t)));
        let along = |[a, b]: [[f32; 2]; 2]| {
            let (x, y) = (b[0] - a[0], b[1] - a[1]);
            (x.hypot(y), if x == 0.0 && y == 0.0 { [1.0, 0.0] } else { [x / x.hypot(y), y / x.hypot(y)] })
        };
        let ((before, u), (after, v)) = (along(rest), along(now));
        // Two pegs in one place have no direction or distance to go by.
        let stretch = if before > 1e-3 { after / before } else { 1.0 };
        let wide = stretch.max(1e-3).powf(-(eval.number("volume", 100.0) / 100.0).clamp(0.0, 1.0));
        // From the output's axes along and across the line to the input's.
        let (a, b) = (1.0 / stretch, 1.0 / wide);
        let inverse = [
            u[0] * a * v[0] + u[1] * b * v[1],
            u[0] * a * v[1] - u[1] * b * v[0],
            u[1] * a * v[0] - u[0] * b * v[1],
            u[1] * a * v[1] + u[0] * b * v[0],
        ];
        affine::values(inverse, rest[0], now[0])
    }
    moves_its_input!();
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for TwoPoints {
    fn overlay(&self, eval: &Eval) -> Overlay {
        let line = eval.peg("first").zip(eval.peg("second")).map(|(a, b)| Line { points: vec![a.at, b.at], style: Style::Main });
        Overlay { lines: line.into_iter().collect(), handles: vec![] }
    }
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        rest_field(eval)
    }
    fn field(&self, eval: &Eval, id: &str, input: &FieldInput) -> Changes {
        set_rest(eval, id, input)
    }
}
