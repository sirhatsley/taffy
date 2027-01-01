//! Effects that are only settings and shader code. Each setting reaches the
//! shader under its own name, so one of these is quickly made: numbers and
//! switches as they are, a choice as its place in the list.

use crate::{
    Area, Changes, Description, Drag, Eval, GpuType, GpuValue, Handle, Input, Interact, Look, MapResult, NodeType, Overlay, Role, Setting, Socket, ValueType,
};
use studio_model::MATTE;

type Page = [f32; 2];

pub struct Simple {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    /// What it does, in a sentence.
    pub about: &'static str,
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
    about: "",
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
#[macro_export]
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
pub use change_color;

impl Simple {
    pub fn ready(self) -> Box<dyn NodeType> {
        Box::new(self)
    }

    /// From the middle to the corner, or to the side for a radius.
    fn half(&self, eval: &Eval) -> Option<Page> {
        match self.size {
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

impl NodeType for Simple {
    fn describe(&self) -> Description {
        let kind = |s: &Setting| if matches!(s.input, Input::Color { .. }) { GpuType::Vec4 } else { GpuType::Float };
        let mut params: Vec<_> = self.settings.iter().map(|s| (s.name, kind(s))).collect();
        params.extend(self.matte.map(|_| ("connected", GpuType::Float)));
        Description {
            label: self.label.into(),
            group: self.group.into(),
            about: self.about.into(),
            settings: self.settings.into(),
            inputs: self.matte.iter().map(|label| Socket::new(MATTE, label, ValueType::Image)).collect(),
            params: params.into(),
            kernel: self.kernel.into(),
            ..Description::new(self.id, self.role)
        }
    }
    fn starting(&self, page: Page, _frame: i32) -> Vec<(&'static str, f32)> {
        (self.starting)(page)
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let value = |s: &Setting| match s.input {
            Input::Number { default, min, max, .. } => GpuValue::Float(eval.number(s.name, default).clamp(min, max)),
            Input::Switch { default } => GpuValue::Float(f32::from(u8::from(eval.switch(s.name, default)))),
            Input::Choice { options } => GpuValue::Float(eval.choice(s.name, options) as f32),
            Input::Color { default } => GpuValue::Vec4(eval.color(s.name, default)),
            _ => GpuValue::Float(0.0),
        };
        let connected = self.matte.iter().map(|_| GpuValue::Float(f32::from(u8::from(eval.is_connected(MATTE)))));
        self.settings.iter().map(value).chain(connected).collect()
    }
    fn area(&self, values: &[GpuValue], input: Area) -> Area {
        let numbers: Vec<f32> = values.iter().map(|v| if let GpuValue::Float(n) = v { *n } else { 0.0 }).collect();
        if self.role == Role::Source {
            return self.bounds.map_or(Area::EVERYWHERE, |bounds| bounds(&numbers));
        }
        let reach = (self.reach)(&numbers);
        if reach > 0.0 { input.grown(reach) } else { input }
    }
    // None of these move the picture, so tools work on it as it is.
    fn to_input(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
    fn to_output(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        MapResult::Point(point)
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for Simple {
    fn overlay(&self, eval: &Eval) -> Overlay {
        let Some(place) = self.place else { return Overlay::default() };
        let at = |names: [&str; 2]| names.map(|n| eval.number(n, 0.0));
        let middle = at(place);
        let from = Some(middle);
        let mut handles = vec![Handle::new(0, middle, Look::Move, if self.end.is_some() { "Move the start" } else { "Move the middle" })];
        handles.extend(self.end.map(|end| Handle { from, ..Handle::new(1, at(end), Look::Point, "Move the end") }));
        if let Some(size) = self.half(eval) {
            let [x, y] = turned(size, eval.number("angle", 0.0));
            let hint = if self.size.len() > 1 { "Change the size. Shift keeps the proportions" } else { "Change the size" };
            handles.push(Handle { from, ..Handle::new(2, [middle[0] + x, middle[1] + y], Look::Resize, hint) });
        }
        Overlay { handles, lines: vec![] }
    }
    fn drag(&self, eval: &Eval, drag: &Drag) -> Changes {
        let Some(place) = self.place else { return Changes::none() };
        match (drag.handle, self.end, self.size) {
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
}
