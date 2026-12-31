use crate::json::{self, Fields, Object, Result, Value, err};
use crate::record::{Record, numbers, write_numbers};
use crate::Id;
use std::collections::BTreeMap;

/// Settings and shared items used by every scene in a project.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub id: Id,
    pub name: String,
    pub resolution: [u32; 2],
    /// Frames per second as a fraction, such as `[24000, 1001]`.
    pub frame_rate: [u32; 2],
    pub scenes: Vec<Id>,
    pub color_models: ColorModels,
    pub extra: Object,
}

/// The groups of named colors in a project.
pub type ColorModels = BTreeMap<Id, ColorModel>;

/// A group of named colors, such as those of one character.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorModel {
    pub name: String,
    pub colors: BTreeMap<Id, NamedColor>,
    /// The order that the colors are listed in. See [`ColorModel::sorted`].
    pub order: Vec<Id>,
    /// Where the group is among the others. See [`sorted_models`].
    pub place: i32,
    pub extra: Object,
}

impl ColorModel {
    pub fn new(name: &str) -> ColorModel {
        ColorModel { name: name.into(), colors: BTreeMap::new(), order: vec![], place: 0, extra: vec![] }
    }
    /// Adds a color at the end.
    pub fn add(&mut self, id: Id, color: NamedColor) {
        self.order = self.sorted().into_iter().map(|c| c.0.clone()).filter(|c| *c != id).chain([id.clone()]).collect();
        self.colors.insert(id, color);
    }
    /// The colors in the order they are listed. Ones that have no place in it,
    /// such as those from older files, come last.
    pub fn sorted(&self) -> Vec<(&Id, &NamedColor)> {
        let mut out: Vec<(&Id, &NamedColor)> = vec![];
        for id in self.order.iter().chain(self.colors.keys()) {
            if let Some(found) = self.colors.get_key_value(id).filter(|(id, _)| !out.iter().any(|c| c.0 == *id)) {
                out.push(found);
            }
        }
        out
    }
}

/// The groups of colors in the order they are listed.
pub fn sorted_models(models: &ColorModels) -> Vec<(&Id, &ColorModel)> {
    let mut out: Vec<_> = models.iter().collect();
    out.sort_by_key(|(_, m)| m.place);
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct NamedColor {
    pub name: String,
    pub space: String,
    /// Linear, and may exceed 1.
    pub rgba: [f32; 4],
    pub extra: Object,
}

impl NamedColor {
    /// A color in linear sRGB.
    pub fn new(name: &str, rgba: [f32; 4]) -> NamedColor {
        NamedColor { name: name.into(), space: "linear-srgb".into(), rgba, extra: vec![] }
    }
}

impl Project {
    pub fn new(name: &str) -> Project {
        Project {
            id: Id::new("p"),
            name: name.into(),
            resolution: [1920, 1080],
            frame_rate: [24, 1],
            scenes: vec![],
            color_models: BTreeMap::new(),
            extra: vec![],
        }
    }
}

fn pair(v: Value) -> Result<[u32; 2]> {
    match v.as_array()? {
        [a, b] => match [a.as_int()?, b.as_int()?] {
            [0, _] | [_, 0] => err("must be above zero"),
            pair => Ok(pair),
        },
        _ => err("expected two whole numbers"),
    }
}

/// Color models are separate files, so they are not part of this record.
impl Record for Project {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        Ok(Project {
            id: f.read("id", |v| v.as_id())?,
            name: f.string("name")?,
            resolution: f.read("resolution", pair)?,
            frame_rate: f.read("frameRate", pair)?,
            scenes: f.read("scenes", |v| json::list(&v, Value::as_id))?,
            color_models: BTreeMap::new(),
            extra: f.rest(),
        })
    }
    fn write(&self) -> Value {
        let pair = |p: [u32; 2]| Value::Array(p.iter().map(|n| Value::int((*n).into())).collect());
        let mut out: Object = vec![
            ("id".into(), Value::id(&self.id)),
            ("name".into(), Value::text(&self.name)),
            ("resolution".into(), pair(self.resolution)),
            ("frameRate".into(), pair(self.frame_rate)),
            ("scenes".into(), Value::Array(self.scenes.iter().map(Value::id).collect())),
        ];
        out.extend(self.extra.iter().cloned());
        Value::Object(out)
    }
}

impl Record for ColorModel {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        let colors = f.read("colors", |v| {
            v.into_object()?
                .into_iter()
                .map(|(id, v)| {
                    let id = Value::text(id).as_id()?;
                    Ok((id, NamedColor::read(v)?))
                })
                .collect()
        })?;
        let order = f.read_or("order", vec![], |v| json::list(&v, Value::as_id))?;
        let place = f.read_or("place", 0, |v| v.as_int())?;
        Ok(ColorModel { name: f.string("name")?, colors, order, place, extra: f.rest() })
    }
    fn write(&self) -> Value {
        let colors = self.colors.iter().map(|(id, c)| (id.to_string(), c.write())).collect();
        let mut out: Object =
            vec![("name".into(), Value::text(&self.name)), ("colors".into(), Value::Object(colors))];
        if !self.order.is_empty() {
            out.push(("order".into(), Value::Array(self.order.iter().map(Value::id).collect())));
        }
        if self.place != 0 {
            out.push(("place".into(), Value::int(self.place.into())));
        }
        out.extend(self.extra.iter().cloned());
        Value::Object(out)
    }
}

impl Record for NamedColor {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        Ok(NamedColor {
            name: f.string("name")?,
            space: f.string("space")?,
            rgba: f.read("rgba", |v| numbers(&v))?,
            extra: f.rest(),
        })
    }
    fn write(&self) -> Value {
        let mut out: Object = vec![
            ("name".into(), Value::text(&self.name)),
            ("space".into(), Value::text(&self.space)),
            ("rgba".into(), write_numbers(&self.rgba)),
        ];
        out.extend(self.extra.iter().cloned());
        Value::Object(out)
    }
}
