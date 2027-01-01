//! `plugin.json`, which says what a plugin is and has.

use crate::declared::{Declared, Reach, params};
use std::collections::BTreeSet;
use std::fmt;
use studio_api::text::{keep, keep_all};
use studio_api::{Description, Input, Role, Setting, Socket, Upgrade, UpgradeStep, ValueType};
use studio_model::{MATTE, is_plugin_id};
use studio_model::json::{self, Fields, Object, Result, Value, err};

pub use studio_api::VERSION as API;

const FORMAT: &str = "taffy.plugin";

/// The version of a plugin, such as `1.2.0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub [u32; 3]);

impl Version {
    pub fn parse(text: &str) -> Option<Version> {
        let parts: Vec<u32> = text.split('.').map(|p| p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse().ok())?).collect::<Option<_>>()?;
        Some(Version(parts.try_into().ok()?))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a}.{b}.{c}")
    }
}

/// What a plugin says about itself.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    /// Permanent, such as `acme-swirls`.
    pub id: String,
    pub name: String,
    pub version: Version,
    /// These may be empty.
    pub about: String,
    pub author: String,
    pub license: String,
    pub website: String,
}

pub(crate) struct Manifest {
    pub about: About,
    /// The nodes, each with the file that has its shader.
    pub nodes: Vec<(Declared, String)>,
    /// What wasn't understood, for the author.
    pub warnings: Vec<String>,
}

/// Text for one line of the interface.
fn line(v: Value) -> Result<String> {
    let text = v.as_str()?.trim();
    if text.chars().any(char::is_control) { err("must be a single line") } else if text.chars().count() > 300 { err("is too long") } else { Ok(text.into()) }
}
fn needed(v: Value) -> Result<String> {
    line(v).and_then(|t| if t.is_empty() { err("is empty") } else { Ok(t) })
}

/// Reads a list, and says which entry something is wrong with. Entries are known by
/// one of their fields.
fn each<T>(v: Value, known_by: &str, mut read: impl FnMut(Fields) -> Result<T>) -> Result<Vec<T>> {
    let mut out = vec![];
    for (i, v) in v.as_array()?.iter().enumerate() {
        let object = v.clone().into_object()?;
        let name = object.iter().find(|(k, _)| k == known_by).and_then(|(_, v)| v.as_str().ok()).map_or(format!("number {}", i + 1), |n| format!("\"{n}\""));
        out.push(read(Fields::new(v.clone())?).or_else(|e| err(format!("{name}: {e}")))?);
    }
    Ok(out)
}

fn unknown(what: &str, rest: Object, warnings: &mut Vec<String>) {
    // A place for whatever the author's own tools need.
    warnings.extend(rest.into_iter().filter(|(k, _)| k != "$schema" && k != "extra").map(|(k, _)| format!("{what}: \"{k}\" means nothing here")));
}

impl Manifest {
    pub fn read(text: &str) -> Result<Manifest> {
        let mut f = Fields::new(json::parse(text)?)?;
        if f.string("format")? != FORMAT {
            return err(format!("\"format\" must be \"{FORMAT}\""));
        }
        // Before anything else, since the rest may look different there.
        let api: u32 = f.read("api", |v| v.as_int())?;
        if api > API {
            return err("this plugin needs a newer version of Taffy");
        }
        let about = About {
            id: f.read("id", |v| {
                let id = v.as_str()?;
                if !is_plugin_id(id) || id == studio_model::CORE {
                    return err("must be lowercase letters, digits and \"-\", such as \"acme-swirls\"");
                }
                Ok(id.to_string())
            })?,
            name: f.read("name", needed)?,
            version: f.read("version", |v| Version::parse(v.as_str()?).map_or_else(|| err("must be like \"1.0.0\""), Ok))?,
            about: f.read_or("about", String::new(), line)?,
            author: f.read_or("author", String::new(), line)?,
            license: f.read_or("license", String::new(), line)?,
            website: f.read_or("website", String::new(), |v| line(v).and_then(|t| if t.starts_with("https://") { Ok(t) } else { err("must start with https://") }))?,
        };
        let mut warnings = vec![];
        let nodes = f.read("nodes", |v| each(v, "id", |f| node(f, &about, &mut warnings)))?;
        if nodes.is_empty() {
            return err("there are no nodes in it");
        }
        unknown("plugin.json", f.rest(), &mut warnings);
        Ok(Manifest { about, nodes, warnings })
    }
}

fn node(mut f: Fields, plugin: &About, warnings: &mut Vec<String>) -> Result<(Declared, String)> {
    let name = f.read("id", |v| {
        let name = v.as_str()?;
        let fits = name.starts_with(|c: char| c.is_ascii_lowercase()) && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric());
        if fits { Ok(name.to_string()) } else { err("must be letters and digits, starting with a lowercase letter") }
    })?;
    let role = f.read("role", |v| match v.as_str()? {
        "source" => Ok(Role::Source),
        "perLayer" => Ok(Role::PerLayer),
        "flatten" => Ok(Role::Flatten),
        _ => err("must be \"source\", \"perLayer\" or \"flatten\""),
    })?;
    let mut settings = vec![];
    let mut places = vec![];
    for read in f.read_or("settings", vec![], |v| each(v, "name", |f| setting(f, warnings)))? {
        match read {
            Read::One(s) => settings.push(s),
            Read::Place(place, both) => {
                settings.extend(both);
                places.push(place);
            }
        }
    }
    let reach = match f.optional("reach") {
        None => None,
        Some(v) => Some(reach(v, &settings).or_else(|e| err(format!("\"reach\": {e}")))?),
    };
    let id = format!("{}.{name}", plugin.id);
    let matte = f.read_or("matte", None, |v| needed(v).map(Some))?;
    let about = Description {
        version: f.read_or("version", 1, |v| v.as_int().and_then(|n: u32| if n > 0 { Ok(n) } else { err("starts at 1") }))?,
        label: f.read("label", needed)?.into(),
        group: f.read_or("group", plugin.name.clone(), needed)?.into(),
        about: f.read_or("about", String::new(), line)?.into(),
        params: params(&settings, &places, matte.is_some()).into(),
        settings: settings.into(),
        inputs: matte.iter().map(|label| Socket::new(MATTE, keep(label), ValueType::Image)).collect(),
        upgrades: f.read_or("upgrades", vec![], |v| each(v, "from", |f| upgrade(f, warnings)))?,
        ..Description::new(id.clone(), role)
    };
    let node = Declared { about, places, in_place: f.read_or("inPlace", role == Role::Source, |v| v.as_bool())?, reach };
    let shader = f.read("shader", |v| v.as_str().map(String::from))?;
    unknown(&id, f.rest(), warnings);
    Ok((node, shader))
}

/// How a node of an older version becomes the one that this is in.
fn upgrade(mut f: Fields, warnings: &mut Vec<String>) -> Result<Upgrade> {
    let from = f.read("from", |v| v.as_int())?;
    let steps = f.read("steps", |v| each(v, "", |f| step(f, warnings)))?;
    unknown("upgrades", f.rest(), warnings);
    Ok(Upgrade { from, steps })
}

fn step(mut f: Fields, warnings: &mut Vec<String>) -> Result<UpgradeStep> {
    let name = |v: Value| needed(v).map(std::borrow::Cow::Owned);
    let mut has = |key: &str| f.optional(key);
    let step = if let Some(from) = has("rename") {
        UpgradeStep::Rename { from: name(from)?, to: f.read("to", name)? }
    } else if let Some(of) = has("scale") {
        UpgradeStep::Scale { name: name(of)?, by: f.read_or("by", 1.0, |v| v.as_float())?, plus: f.read_or("plus", 0.0, |v| v.as_float())? }
    } else if let Some(of) = has("default") {
        UpgradeStep::Default { name: name(of)?, value: f.read("value", Ok)? }
    } else if let Some(of) = has("remove") {
        UpgradeStep::Remove { name: name(of)? }
    } else {
        return err("must be a \"rename\", a \"scale\", a \"default\" or a \"remove\"");
    };
    unknown("upgrades", f.rest(), warnings);
    Ok(step)
}

enum Read {
    One(Setting),
    /// A place in the picture, which is two numbers with a handle.
    Place(crate::declared::Place, [Setting; 2]),
}

fn setting(mut f: Fields, warnings: &mut Vec<String>) -> Result<Read> {
    let name = keep(&f.string("name")?);
    let label = f.read("label", needed)?;
    let hint = keep(&f.read_or("hint", String::new(), line)?);
    let label = keep(&label);
    let number = |v: Value| v.as_float();
    let kind = f.string("type")?;
    let read = match &*kind {
        "slider" | "size" | "count" => {
            let (min, max) = (f.read("min", number)?, f.read("max", number)?);
            if min >= max {
                return err("\"min\" must be below \"max\"");
            }
            let default = f.read("default", number)?;
            if !(min..=max).contains(&default) {
                return err("\"default\" must be from \"min\" to \"max\"");
            }
            if kind == "size" && min < 0.0 {
                return err("a size can't be below 0");
            }
            Read::One(match &*kind {
                "slider" => Setting::slider(name, label, default, min, max),
                "size" => Setting::size(name, label, default, min, max),
                _ => Setting::count(name, label, default, min, max),
            })
        }
        "number" => Read::One(Setting::number(name, label, f.read("default", number)?, f.read_or("speed", 1.0, number)?)),
        "switch" => Read::One(Setting::switch(name, label, f.read("default", |v| v.as_bool())?)),
        "choice" => {
            let options = f.read("options", |v| json::list(&v, |o| needed(o.clone())))?;
            let different: BTreeSet<&String> = options.iter().collect();
            if options.len() < 2 || different.len() < options.len() {
                return err("\"options\" must be at least two different names");
            }
            Read::One(Setting::choice(name, label, keep_all(&options)))
        }
        "color" => {
            let rgba = f.read("default", |v| json::list(&v, |n| n.as_float())?.try_into().or_else(|_| err("must be four numbers: red, green, blue and alpha, in linear light")))?;
            Read::One(Setting::color(name, label, rgba))
        }
        "place" => {
            let at: [f32; 2] = f.read_or("default", [0.5; 2], |v| json::list(&v, |n| n.as_float())?.try_into().or_else(|_| err("must be two parts of the page, such as [0.5, 0.5] for its middle")))?;
            let [x, y] = ["X", "Y"].map(|axis| (keep(&format!("{name}{axis}")), keep(&format!("{label} {axis}"))));
            let both = [Setting::number(x.0, x.1, at[0] * 1920.0, 1.0).hint(hint), Setting::number(y.0, y.1, at[1] * 1080.0, 1.0).hint(hint)];
            Read::Place(crate::declared::Place { name, label, settings: [x.0, y.0], at }, both)
        }
        other => return err(format!("there is no type \"{other}\". It must be slider, size, count, number, switch, choice, color or place")),
    };
    unknown(name, f.rest(), warnings);
    Ok(match read {
        Read::One(s) => Read::One(s.hint(hint)),
        place => place,
    })
}

fn reach(v: Value, settings: &[Setting]) -> Result<Reach> {
    let known = |name: &str| match settings.iter().find(|s| s.name == name) {
        Some(s) if matches!(s.input, Input::Number { .. }) => Ok(s.name),
        _ => err(format!("there is no number called \"{name}\" in the settings")),
    };
    match &v {
        Value::Object(_) => {
            let mut f = Fields::new(v)?;
            Ok(Reach { setting: Some(known(&f.string("setting")?)?), times: f.read_or("times", 1.0, |v| v.as_float())?, plus: f.read_or("plus", 0.0, |v| v.as_float())? })
        }
        _ if v.as_str().is_ok() => Ok(Reach { setting: Some(known(v.as_str()?)?), times: 1.0, plus: 0.0 }),
        _ => Ok(Reach { setting: None, times: 0.0, plus: v.as_float()? }),
    }
}
