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
    /// Two settings that are a place in the picture, with a handle to drag.
    pub place: Option<[&'static str; 2]>,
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
    place: None,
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
        let handle = |names: [&str; 2]| Handle::new(0, names.map(|n| eval.number(n, 0.0)), Look::Move, "Move the middle");
        Overlay { handles: self.effect.place.map(handle).into_iter().collect(), lines: vec![] }
    }
    fn drag(&self, _eval: &Eval, drag: &Drag) -> Changes {
        self.effect.place.map_or(Changes::none(), |names| Changes::numbers(names.into_iter().zip(drag.to)))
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
