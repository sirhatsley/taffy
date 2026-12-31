//! The color pickers that come with the program. They only use what every plugin
//! can use: the public parts of [`color`](crate::color).

use crate::color::{ColorPicker, Image, PickerInput, Rgba, Swatches, Widget, from_linear, in_space, named as find_named, number, to_linear, with};
use std::sync::{Arc, Mutex};
use studio_model::json::{Object, Value};
use studio_model::{Color, Id, commands as cmd, sorted_models};

pub const WHEEL: &str = "core.wheel";
pub const NAMED: &str = "core.named";
pub const MODEL: &str = "core.model";

pub fn all() -> Vec<Box<dyn ColorPicker>> {
    vec![Box::new(Wheel::default()), Box::new(ModelImage), Box::new(Named)]
}

/// A color from the wheel.
pub fn wheel(rgba: Rgba) -> Color {
    Color::Picked { picker: WHEEL.into(), version: 1, params: Hsl::from(rgba).save() }
}

/// One of the project's named colors.
pub fn named(model: &Id, color: &Id) -> Color {
    Color::Picked { picker: NAMED.into(), version: 1, params: place(model, color) }
}

/// Hue in degrees, and the rest from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hsl {
    hue: f32,
    saturation: f32,
    lightness: f32,
    alpha: f32,
}

impl Hsl {
    fn from([r, g, b, alpha]: Rgba) -> Hsl {
        let c = [r, g, b].map(|n| from_linear(n.clamp(0.0, 1.0)));
        let (high, low) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        let (range, lightness) = (high - low, (high + low) / 2.0);
        if range <= 1e-6 {
            return Hsl { hue: 0.0, saturation: 0.0, lightness, alpha };
        }
        let hue = if high == c[0] {
            ((c[1] - c[2]) / range).rem_euclid(6.0)
        } else if high == c[1] {
            (c[2] - c[0]) / range + 2.0
        } else {
            (c[0] - c[1]) / range + 4.0
        };
        Hsl { hue: hue * 60.0, saturation: range / (1.0 - (2.0 * lightness - 1.0).abs()).max(1e-6), lightness, alpha }
    }

    fn srgb(self) -> [f32; 3] {
        let reach = self.saturation * self.lightness.min(1.0 - self.lightness);
        [0.0, 8.0, 4.0].map(|n| {
            let k = (n + self.hue / 30.0).rem_euclid(12.0);
            self.lightness - reach * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
        })
    }
    fn rgba(self) -> Rgba {
        let [r, g, b] = self.srgb().map(to_linear);
        [r, g, b, self.alpha]
    }

    fn read(params: &Object) -> Result<Hsl, String> {
        // A color from before there were pickers.
        if let Ok(Color::Fixed { space, rgba }) = <Color as studio_model::Record>::read(Value::Object(params.clone())) {
            return in_space(&space, rgba).map(Hsl::from);
        }
        let read = |name: &str, default: f32, max: f32| number(params, name).unwrap_or(default).clamp(0.0, max);
        Ok(Hsl {
            hue: number(params, "hue").unwrap_or(0.0).rem_euclid(360.0),
            saturation: read("saturation", 0.0, 1.0),
            lightness: read("lightness", 0.0, 1.0),
            alpha: read("alpha", 1.0, 1.0),
        })
    }
    fn save(self) -> Object {
        let all = [("hue", self.hue), ("saturation", self.saturation), ("lightness", self.lightness), ("alpha", self.alpha)];
        all.map(|(name, n)| (name.to_string(), Value::float(n))).to_vec()
    }
}

/// Hue around a wheel, with saturation from the middle outwards, and sliders.
#[derive(Default)]
struct Wheel {
    /// The last wheel that was drawn, and its lightness.
    drawn: Mutex<Option<(f32, Arc<Image>)>>,
}

/// The size of the wheel in pixels.
const SIZE: usize = 192;

impl Wheel {
    fn image(&self, lightness: f32) -> Arc<Image> {
        // The wheel would be all black or white at the ends.
        let lightness = lightness.clamp(0.12, 0.9);
        let mut drawn = self.drawn.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, image)) = drawn.as_ref().filter(|(l, _)| *l == lightness) {
            return image.clone();
        }
        let middle = SIZE as f32 / 2.0;
        let pixel = |i: usize| {
            let (x, y) = ((i % SIZE) as f32 + 0.5 - middle, (i / SIZE) as f32 + 0.5 - middle);
            let away = x.hypot(y) / (middle - 1.0);
            let color = Hsl { hue: y.atan2(x).to_degrees(), saturation: away.min(1.0), lightness, alpha: 1.0 }.srgb();
            let edge = ((1.0 - away) * middle + 0.5).clamp(0.0, 1.0);
            let [r, g, b] = color.map(|n| (n * 255.0).round() as u8);
            [r, g, b, (edge * 255.0) as u8]
        };
        let image = Arc::new(Image { name: "wheel".into(), size: [SIZE; 2], pixels: (0..SIZE * SIZE).map(pixel).collect() });
        *drawn = Some((lightness, image.clone()));
        image
    }
}

impl ColorPicker for Wheel {
    fn id(&self) -> &str {
        WHEEL
    }
    fn label(&self) -> &str {
        "Color wheel"
    }
    fn resolve(&self, params: &Object, _colors: &Swatches) -> Result<Rgba, String> {
        // One that was never changed keeps its exact value, which can exceed 1.
        match <Color as studio_model::Record>::read(Value::Object(params.clone())) {
            Ok(Color::Fixed { space, rgba }) => in_space(&space, rgba),
            _ => Hsl::read(params).map(Hsl::rgba),
        }
    }
    fn start(&self, from: Rgba, _colors: &Swatches) -> Object {
        Hsl::from(from).save()
    }
    fn view(&self, params: &Object, _colors: &Swatches) -> Vec<Widget> {
        let now = Hsl::read(params).unwrap_or(Hsl { hue: 0.0, saturation: 0.0, lightness: 0.0, alpha: 1.0 });
        let (sin, cos) = now.hue.to_radians().sin_cos();
        let reach = SIZE as f32 / 2.0 - 1.0;
        let mark = [cos, sin].map(|n| SIZE as f32 / 2.0 + n * now.saturation * reach);
        let along = |change: &dyn Fn(f32) -> Hsl| (0..=12).map(|i| change(i as f32 / 12.0).rgba()).collect();
        let slider = |id, label: &str, value, colors| Widget::Slider { id, label: label.into(), value, min: 0.0, max: 1.0, colors };
        vec![
            Widget::Image { id: 0, image: self.image(now.lightness), mark: Some(mark), width: Some(SIZE as f32) },
            slider(1, "Saturation", now.saturation, along(&|n| Hsl { saturation: n, alpha: 1.0, ..now })),
            slider(2, "Lightness", now.lightness, along(&|n| Hsl { lightness: n, alpha: 1.0, ..now })),
            slider(3, "Opacity", now.alpha, along(&|n| Hsl { alpha: n, ..now })),
        ]
    }
    fn input(&self, params: &Object, input: &PickerInput, _colors: &Swatches) -> Option<Object> {
        let now = Hsl::read(params).ok()?;
        let new = match *input {
            PickerInput::Point { at, .. } => {
                let [x, y] = at.map(|n| n - SIZE as f32 / 2.0);
                let saturation = (x.hypot(y) / (SIZE as f32 / 2.0 - 1.0)).min(1.0);
                // Black and white have no hue to see, so give them some light.
                let lightness = if (0.02..=0.98).contains(&now.lightness) { now.lightness } else { 0.5 };
                Hsl { hue: y.atan2(x).to_degrees().rem_euclid(360.0), saturation, lightness, ..now }
            }
            PickerInput::Slide { id: 1, value } => Hsl { saturation: value, ..now },
            PickerInput::Slide { id: 2, value } => Hsl { lightness: value, ..now },
            PickerInput::Slide { id: 3, value } => Hsl { alpha: value, ..now },
            _ => return None,
        };
        Some(new.save())
    }
}

/// A place on a picture, such as a sheet with a character's colors. The place is
/// saved and not the color, so painting over the picture changes everything
/// that uses it.
struct ModelImage;

impl ModelImage {
    fn image<'a>(&self, params: &Object, colors: &Swatches<'a>) -> Option<(&'a Id, &'a Arc<Image>)> {
        let id = params.iter().find(|(key, _)| key == "image")?.1.as_id().ok()?;
        colors.images.get_key_value(&id)
    }
    fn place(&self, image: &Id, at: [f32; 2]) -> Object {
        with(&vec![], [("image", Value::id(image)), ("x", Value::float(at[0])), ("y", Value::float(at[1]))])
    }
}

/// The place on a picture with the color that is closest to another one.
fn closest(image: &Image, to: Rgba) -> [f32; 2] {
    let to = [to[0], to[1], to[2]].map(|n| from_linear(n.clamp(0.0, 1.0)) * 255.0);
    let far = |p: &[u8; 4]| (0..3).map(|k| (f32::from(p[k]) - to[k]).powi(2)).sum::<f32>() + if p[3] < 128 { 1e6 } else { 0.0 };
    let Some(best) = image.pixels.iter().min_by(|a, b| far(a).total_cmp(&far(b))) else { return [0.0; 2] };
    // In the middle of that color, away from edges that may be painted again.
    let width = image.size[0].max(1);
    let places = || image.pixels.iter().enumerate().filter(|(_, p)| *p == best).map(|(i, _)| [(i % width) as f32, (i / width) as f32]);
    let count = places().count() as f32;
    let middle = [0, 1].map(|k| places().map(|p| f64::from(p[k])).sum::<f64>() as f32 / count);
    let away = |p: &[f32; 2]| (p[0] - middle[0]).hypot(p[1] - middle[1]);
    places().min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or_default()
}

impl ColorPicker for ModelImage {
    fn id(&self) -> &str {
        MODEL
    }
    fn label(&self) -> &str {
        "Color model"
    }
    fn resolve(&self, params: &Object, colors: &Swatches) -> Result<Rgba, String> {
        let (_, image) = self.image(params, colors).ok_or("this color's color model picture is missing")?;
        let at = |name| number(params, name).unwrap_or(0.0);
        image.pixel(at("x"), at("y")).ok_or_else(|| format!("this color is outside the color model \"{}\"", image.name))
    }
    fn start(&self, from: Rgba, colors: &Swatches) -> Object {
        colors.images.iter().next().map_or(vec![], |(id, image)| self.place(id, closest(image, from)))
    }
    fn view(&self, params: &Object, colors: &Swatches) -> Vec<Widget> {
        let mut out = vec![];
        let shown = self.image(params, colors);
        if !colors.images.is_empty() {
            let chosen = shown.and_then(|(id, _)| colors.images.keys().position(|i| i == id));
            let options = colors.images.values().map(|i| i.name.clone()).collect();
            out.push(Widget::Choice { id: 0, label: "Picture".into(), options, chosen: chosen.unwrap_or(usize::MAX) });
        }
        match shown {
            Some((_, image)) => {
                let mark = number(params, "x").zip(number(params, "y")).map(|(x, y)| [x, y]);
                out.push(Widget::Image { id: 1, image: image.clone(), mark, width: None });
            }
            None if params.is_empty() || colors.images.is_empty() => {
                out.push(Widget::Text("Add a PNG picture, then click on it to use its colors.".into()));
            }
            None => out.push(Widget::Text("This color's picture is missing. Choose another one.".into())),
        }
        out.push(Widget::AddImages { id: 2, label: "Add pictures...".into() });
        out
    }
    fn input(&self, params: &Object, input: &PickerInput, colors: &Swatches) -> Option<Object> {
        let now = self.resolve(params, colors).unwrap_or([0.0, 0.0, 0.0, 1.0]);
        match input {
            PickerInput::Point { at, .. } => {
                let (id, image) = self.image(params, colors)?;
                let inside = |k: usize| at[k].floor().clamp(0.0, image.size[k].saturating_sub(1) as f32);
                Some(self.place(id, [inside(0), inside(1)]))
            }
            PickerInput::Choose { index, .. } => {
                let (id, image) = colors.images.iter().nth(*index)?;
                Some(self.place(id, closest(image, now)))
            }
            PickerInput::Added { images, .. } => {
                let (id, image) = colors.images.get_key_value(images.first()?)?;
                Some(self.place(id, closest(image, now)))
            }
            PickerInput::Slide { .. } | PickerInput::Name { .. } => None,
        }
    }
}

/// The project's named colors, in their groups.
struct Named;

impl Named {
    fn ids(&self, params: &Object) -> Option<(Id, Id)> {
        let read = |name: &str| params.iter().find(|(key, _)| key == name)?.1.as_id().ok();
        read("model").zip(read("color"))
    }
}

impl ColorPicker for Named {
    fn id(&self) -> &str {
        NAMED
    }
    fn label(&self) -> &str {
        "Named colors"
    }
    fn resolve(&self, params: &Object, colors: &Swatches) -> Result<Rgba, String> {
        let (model, color) = self.ids(params).ok_or("no color is chosen")?;
        find_named(colors, &model, &color)
    }
    /// Only starts with a color that looks the same. Looking at the list never
    /// changes a color that has no name yet.
    fn start(&self, from: Rgba, colors: &Swatches) -> Object {
        let same = |c: &Rgba| c.iter().zip(from).all(|(a, b)| (a - b).abs() < 1e-3);
        let all = sorted_models(colors.models).into_iter().flat_map(|(model, m)| m.sorted().into_iter().map(move |(id, c)| (model, id, c.rgba)));
        all.into_iter().find(|(.., rgba)| same(rgba)).map_or(vec![], |(model, id, _)| place(model, id))
    }
    fn view(&self, params: &Object, colors: &Swatches) -> Vec<Widget> {
        let ids = self.ids(params);
        // The group is the one that it is in now.
        let chosen = ids.as_ref().and_then(|(model, id)| Some((cmd::group_of(colors.models, model, id)?.0.clone(), id.clone())));
        let gone = ids.is_some() && chosen.is_none();
        let note = gone.then(|| Widget::Text("This named color was deleted. Choose another one.".into()));
        note.into_iter().chain([Widget::Named { id: 0, chosen }]).collect()
    }
    fn input(&self, _params: &Object, input: &PickerInput, _colors: &Swatches) -> Option<Object> {
        let PickerInput::Name { group, color, .. } = input else { return None };
        Some(place(group, color))
    }
}

fn place(model: &Id, color: &Id) -> Object {
    vec![("model".into(), Value::id(model)), ("color".into(), Value::id(color))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Registry;
    use studio_model::{ColorModel, ColorModels, NamedColor};

    #[test]
    fn named_colors_are_found_in_any_group_and_never_replace_one_without_a_name() {
        let [hero, sky, skin] = ["cm-hero", "cm-sky", "k-skin"].map(|id| Id::parse(id).unwrap());
        let mut group = ColorModel::new("Sky");
        group.add(skin.clone(), NamedColor::new("Skin", [0.5, 0.2, 0.1, 1.0]));
        let (registry, images, models) = (Registry::builtin(), Default::default(), ColorModels::from([(hero.clone(), ColorModel::new("Hero")), (sky.clone(), group)]));
        let colors = Swatches::new(&registry, &models, &images);
        // Saved while it was in the other group.
        let color = named(&hero, &skin);
        assert_eq!(colors.resolve(&color).unwrap(), [0.5, 0.2, 0.1, 1.0]);
        let Color::Picked { params, .. } = &color else { panic!() };
        assert!(matches!(&Named.view(params, &colors)[..], [Widget::Named { chosen: Some((group, _)), .. }] if *group == sky));
        assert_eq!(Named.start([0.5, 0.2, 0.1, 1.0], &colors), place(&sky, &skin));
        assert_eq!(Named.start([0.4, 0.2, 0.1, 1.0], &colors), vec![]);
        let gone = Swatches::new(&registry, const { &ColorModels::new() }, &images);
        assert!(gone.resolve(&color).is_err());
        assert!(matches!(&Named.view(params, &gone)[..], [Widget::Text(_), Widget::Named { chosen: None, .. }]));
    }

    #[test]
    fn the_wheel_keeps_colors() {
        for rgba in [[0.2, 0.7, 0.05, 0.5], [0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0], [0.3, 0.3, 0.3, 1.0], [0.9, 0.0, 0.8, 1.0], [0.0, 0.01, 1.0, 1.0]] {
            let back = Hsl::read(&Hsl::from(rgba).save()).unwrap().rgba();
            assert!(rgba.iter().zip(back).all(|(a, b)| (a - b).abs() < 1e-3), "{rgba:?} {back:?}");
        }
    }
}
