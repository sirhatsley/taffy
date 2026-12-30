//! Effects that are only settings and shader code. Each setting reaches the
//! shader under its own name, so one of these is quickly made: numbers and
//! switches as they are, a choice as its place in the list.

use crate::{
    Area, Changes, Drag, Eval, GpuType, GpuValue, Handle, Input, Look, MapResult, NodeType, Overlay, Role, Setting, Socket, ValueType,
};
use studio_model::MATTE;

type Page = [f32; 2];

pub struct Simple {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub role: Role,
    pub settings: &'static [Setting],
    /// What the user sees for the second picture, if there is one. The shader
    /// gets `connected`, which is 1 if something is there.
    pub matte: Option<&'static str>,
    /// How far things can show outside the input, from the values of the settings.
    pub reach: fn(&[f32]) -> f32,
    /// Where something without an input shows, from the same values. A color
    /// counts as 0 there. Without this, it is everywhere.
    pub bounds: Option<fn(&[f32]) -> Area>,
    /// Two settings that are a place in the picture, with a handle to drag.
    pub place: Option<[&'static str; 2]>,
    /// Another place, with a line to it from the first one.
    pub end: Option<[&'static str; 2]>,
    /// The settings for a width and a height around the first place, or for one
    /// radius. They get a handle too, which turns with the setting `angle`.
    pub size: &'static [&'static str],
    pub starting: fn(Page) -> Vec<(&'static str, f32)>,
    pub kernel: &'static str,
}

/// Something that changes colors where they are.
pub const COLOR: Simple = Simple {
    id: "",
    label: "",
    group: "Color",
    // The front color hides the others at each point of the picture, so layers
    // can be changed one by one.
    role: Role::PerLayer,
    settings: &[],
    matte: None,
    reach: |_| 0.0,
    bounds: None,
    place: None,
    end: None,
    size: &[],
    starting: |_| vec![],
    kernel: "",
};

/// Something that mixes places of its input, so it needs all of it.
pub const FILTER: Simple = Simple { group: "Filter", role: Role::Flatten, ..COLOR };

/// Shader code that changes `c`, a color in linear light that isn't multiplied by
/// its opacity.
macro_rules! change_color {
    ($code:literal) => {
        concat!(
            "fn sample(p: vec2f, ctx: Ctx) -> vec4f {
                let source = input_image(p, ctx);
                if (source.a <= 0.0) { return source; }
                var c = source.rgb / source.a;
                var opacity = source.a;
                ",
            $code,
            "
                return vec4f(max(c, vec3f(0.0)) * opacity, opacity);
            }"
        )
    };
}
pub(crate) use change_color;

/// A simple effect, ready to be used.
pub struct Ready {
    effect: Simple,
    params: Vec<(&'static str, GpuType)>,
    inputs: Vec<Socket>,
}

impl Simple {
    pub fn ready(self) -> Box<dyn NodeType> {
        let kind = |s: &Setting| if matches!(s.input, Input::Color { .. }) { GpuType::Vec4 } else { GpuType::Float };
        let mut params: Vec<_> = self.settings.iter().map(|s| (s.name, kind(s))).collect();
        let inputs: Vec<Socket> = self.matte.iter().map(|label| Socket::new(MATTE, label, ValueType::Image)).collect();
        params.extend(inputs.iter().map(|_| ("connected", GpuType::Float)));
        Box::new(Ready { effect: self, params, inputs })
    }
}

impl Ready {
    /// From the middle to the corner, or to the side for a radius.
    fn half(&self, eval: &Eval) -> Option<Page> {
        match self.effect.size {
            [width, height] => Some([eval.number(width, 0.0) / 2.0, eval.number(height, 0.0) / 2.0]),
            [radius] => Some([eval.number(radius, 0.0), 0.0]),
            _ => None,
        }
    }
}

fn turned([x, y]: Page, angle: f32) -> Page {
    let (sin, cos) = angle.to_radians().sin_cos();
    [x * cos - y * sin, x * sin + y * cos]
}

impl NodeType for Ready {
    fn id(&self) -> &str {
        self.effect.id
    }
    fn label(&self) -> &str {
        self.effect.label
    }
    fn group(&self) -> &str {
        self.effect.group
    }
    fn role(&self) -> Role {
        self.effect.role
    }
    fn settings(&self) -> &[Setting] {
        self.effect.settings
    }
    fn inputs(&self) -> &[Socket] {
        &self.inputs
    }
    fn starting(&self, page: Page, _frame: i32) -> Vec<(&'static str, f32)> {
        (self.effect.starting)(page)
    }
    fn overlay(&self, eval: &Eval) -> Overlay {
        let Some(place) = self.effect.place else { return Overlay::default() };
        let at = |names: [&str; 2]| names.map(|n| eval.number(n, 0.0));
        let middle = at(place);
        let from = Some(middle);
        let mut handles = vec![Handle::new(0, middle, Look::Move, if self.effect.end.is_some() { "Move the start" } else { "Move the middle" })];
        handles.extend(self.effect.end.map(|end| Handle { from, ..Handle::new(1, at(end), Look::Point, "Move the end") }));
        if let Some(size) = self.half(eval) {
            let [x, y] = turned(size, eval.number("angle", 0.0));
            let hint = if self.effect.size.len() > 1 { "Change the size. Shift keeps the proportions" } else { "Change the size" };
            handles.push(Handle { from, ..Handle::new(2, [middle[0] + x, middle[1] + y], Look::Resize, hint) });
        }
        Overlay { handles, lines: vec![] }
    }
    fn drag(&self, eval: &Eval, drag: &Drag) -> Changes {
        let Some(place) = self.effect.place else { return Changes::none() };
        match (drag.handle, self.effect.end, self.effect.size) {
            (1, Some(end), _) => Changes::numbers(end.into_iter().zip(drag.to)),
            (2, _, size) => {
                let middle = place.map(|n| eval.number(n, 0.0));
                let away = [drag.to[0] - middle[0], drag.to[1] - middle[1]];
                let [x, y] = turned(away, -eval.number("angle", 0.0)).map(f32::abs);
                match (size, self.half(eval)) {
                    ([width, height], Some([w, h])) if drag.shift => {
                        let by = (x * w + y * h) / (w * w + h * h).max(1e-6);
                        Changes::numbers([(*width, 2.0 * w * by), (*height, 2.0 * h * by)])
                    }
                    ([width, height], _) => Changes::numbers([(*width, 2.0 * x), (*height, 2.0 * y)]),
                    ([radius], _) => Changes::numbers([(*radius, x.hypot(y))]),
                    _ => Changes::none(),
                }
            }
            _ => Changes::numbers(place.into_iter().zip(drag.to)),
        }
    }
    fn params(&self) -> &[(&str, GpuType)] {
        &self.params
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let value = |s: &Setting| match s.input {
            Input::Number { default, min, max, .. } => GpuValue::Float(eval.number(s.name, default).clamp(min, max)),
            Input::Switch { default } => GpuValue::Float(f32::from(u8::from(eval.switch(s.name, default)))),
            Input::Choice { options } => GpuValue::Float(eval.choice(s.name, options) as f32),
            Input::Color { default } => GpuValue::Vec4(eval.color(s.name, default)),
            _ => GpuValue::Float(0.0),
        };
        let connected = self.inputs.iter().map(|i| GpuValue::Float(f32::from(u8::from(eval.is_connected(i.name)))));
        self.effect.settings.iter().map(value).chain(connected).collect()
    }
    fn area(&self, values: &[GpuValue], input: Area) -> Area {
        let numbers: Vec<f32> = values.iter().map(|v| if let GpuValue::Float(n) = v { *n } else { 0.0 }).collect();
        if self.effect.role == Role::Source {
            return self.effect.bounds.map_or(Area::EVERYWHERE, |bounds| bounds(&numbers));
        }
        let reach = (self.effect.reach)(&numbers);
        if reach > 0.0 { input.grown(reach) } else { input }
    }
    // None of these move the picture, so tools work on it as it is.
    fn to_input(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
    fn to_output(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
    fn kernel(&self) -> &str {
        self.effect.kernel
    }
}
