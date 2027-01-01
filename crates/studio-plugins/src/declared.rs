//! A node that is described by data and a shader, without any code of its own.

use studio_api::{Area, Changes, Description, Drag, Eval, GpuType, GpuValue, Handle, Input, Interact, Look, MapResult, NodeType, Overlay, Role, Setting};

/// A place in the picture, with a handle. The shader gets it as one point.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    pub name: &'static str,
    pub label: &'static str,
    /// The two numbers that it is saved as.
    pub settings: [&'static str; 2],
    /// Where it is on a new node, as a part of the page.
    pub at: [f32; 2],
}

/// How far a node draws outside of its input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reach {
    pub setting: Option<&'static str>,
    pub times: f32,
    pub plus: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct Declared {
    pub about: Description,
    pub places: Vec<Place>,
    /// Whether each point of the input stays where it is, so that tools can work
    /// through the node.
    pub in_place: bool,
    /// Without this, the node is drawn everywhere.
    pub reach: Option<Reach>,
}

/// The settings that aren't half of a place.
fn alone<'a>(settings: &'a [Setting], places: &'a [Place]) -> impl Iterator<Item = &'a Setting> {
    settings.iter().filter(|s| !places.iter().any(|p| p.settings.contains(&s.name)))
}

/// What the shader gets: every setting under its own name, places as one point each,
/// and `connected` for the second picture.
pub(crate) fn params(settings: &[Setting], places: &[Place], matte: bool) -> Vec<(&'static str, GpuType)> {
    let kind = |s: &Setting| if matches!(s.input, Input::Color { .. }) { GpuType::Vec4 } else { GpuType::Float };
    let mut out: Vec<_> = alone(settings, places).map(|s| (s.name, kind(s))).collect();
    out.extend(places.iter().map(|p| (p.name, GpuType::Vec2)));
    out.extend(matte.then_some(("connected", GpuType::Float)));
    out
}

impl Declared {
    fn at(&self, eval: &Eval, place: &Place) -> [f32; 2] {
        [0, 1].map(|i| eval.number(place.settings[i], place.at[i] * [1920.0, 1080.0][i]))
    }
}

impl NodeType for Declared {
    fn describe(&self) -> Description {
        self.about.clone()
    }
    fn starting(&self, page: [f32; 2], _frame: i32) -> Vec<(&'static str, f32)> {
        self.places.iter().flat_map(|p| [0, 1].map(|i| (p.settings[i], page[i] * p.at[i]))).collect()
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        let switch = |on: bool| GpuValue::Float(if on { 1.0 } else { 0.0 });
        let value = |s: &Setting| match s.input {
            // A wire can bring any number, and the shader relies on the limits.
            Input::Number { default, min, max, .. } => GpuValue::Float(eval.number(s.name, default).clamp(min, max)),
            Input::Switch { default } => switch(eval.switch(s.name, default)),
            Input::Choice { options } => GpuValue::Float(eval.choice(s.name, options) as f32),
            Input::Color { default } => GpuValue::Vec4(eval.color(s.name, default)),
            _ => GpuValue::Float(0.0),
        };
        let mut out: Vec<GpuValue> = alone(&self.about.settings, &self.places).map(value).collect();
        out.extend(self.places.iter().map(|p| GpuValue::Vec2(self.at(eval, p))));
        out.extend(self.about.inputs.iter().map(|i| switch(eval.is_connected(i.name))));
        out
    }
    fn area(&self, values: &[GpuValue], input: Area) -> Area {
        let Some(reach) = self.reach.filter(|_| self.about.role != Role::Source) else { return Area::EVERYWHERE };
        let number = reach.setting.and_then(|name| match values.get(self.about.params.iter().position(|p| p.0 == name)?)? {
            GpuValue::Float(n) => Some(*n),
            _ => None,
        });
        input.grown((number.unwrap_or(0.0) * reach.times + reach.plus).max(0.0))
    }
    fn to_input(&self, _values: &[GpuValue], point: [f32; 2]) -> MapResult {
        if self.in_place { MapResult::Point(point) } else { MapResult::Unsupported }
    }
    fn to_output(&self, values: &[GpuValue], point: [f32; 2]) -> MapResult {
        self.to_input(values, point)
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for Declared {
    fn overlay(&self, eval: &Eval) -> Overlay {
        let handles = self.places.iter().enumerate().map(|(i, p)| Handle::new(i, self.at(eval, p), if i == 0 { Look::Move } else { Look::Point }, p.label));
        Overlay { handles: handles.collect(), lines: vec![] }
    }
    fn drag(&self, _eval: &Eval, drag: &Drag) -> Changes {
        self.places.get(drag.handle).map_or(Changes::none(), |p| Changes::numbers(p.settings.into_iter().zip(drag.to)))
    }
}
