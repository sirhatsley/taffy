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
    pub color_models: BTreeMap<Id, ColorModel>,
    pub extra: Object,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorModel {
    pub name: String,
    pub colors: BTreeMap<Id, NamedColor>,
    pub extra: Object,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NamedColor {
    pub name: String,
    pub space: String,
    /// Linear, and may exceed 1.
    pub rgba: [f32; 4],
    pub extra: Object,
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
        Ok(ColorModel { name: f.string("name")?, colors, extra: f.rest() })
    }
    fn write(&self) -> Value {
        let colors = self.colors.iter().map(|(id, c)| (id.to_string(), c.write())).collect();
        let mut out: Object =
            vec![("name".into(), Value::text(&self.name)), ("colors".into(), Value::Object(colors))];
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
