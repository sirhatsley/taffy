//! Settings of the program itself, kept between sessions.

use crate::brand::NAME;
use crate::brushes::{Kept, Own};
use crate::onion;
use studio_model::Marker;
use crate::timeline::Shows;
use crate::workspace::{Panel, Workspaces};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use studio_model::json::{self, Fields, Object, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    /// Where the panels are.
    pub workspaces: Workspaces,
    /// Always arrange the graph automatically.
    pub organize: bool,
    /// Leave things out of the graph that show nothing on the current frame.
    pub hide_inactive: bool,
    /// Play the sound of a frame when moving to it.
    pub scrub: bool,
    /// Show the name of the node and the drawing over the picture.
    pub info: bool,
    /// Folders of projects, the last one first.
    pub recent: Vec<PathBuf>,
    /// Where Rhubarb is, for lip-sync.
    pub rhubarb: Option<PathBuf>,
    /// What the timeline shows.
    pub timeline: Shows,
    pub onion: onion::Settings,
    /// Types of nodes that come first in the Node Library.
    pub favorites: BTreeSet<String>,
    /// The user's own brushes, and the ones that come first.
    pub brushes: Kept,
    /// Whether the tutorial was finished once.
    pub learned: bool,
    /// Show named colors without their names.
    pub color_squares: bool,
    /// What the user shows and hides, by the names of nodes' view options.
    pub options: BTreeMap<String, bool>,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { workspaces: Workspaces::default(), organize: false, hide_inactive: false, scrub: true, info: true, recent: vec![], rhubarb: None, timeline: Shows::default(), onion: onion::Settings::default(), favorites: BTreeSet::new(), brushes: Kept::default(), learned: false, color_squares: false, options: BTreeMap::new() }
    }
}

/// The settings file, in the folder named after the program.
fn path(program: &str) -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or(var("HOME").map(|h| h.join(".config")))
    };
    Some(dir?.join(program).join("settings.json"))
}

impl Prefs {
    /// Anything missing or unreadable is the default.
    pub fn load() -> Prefs {
        let text = |program| path(program).and_then(|p| std::fs::read_to_string(p).ok());
        // The program used to be called Animation Studio.
        text(NAME).or_else(|| text("Animation Studio")).and_then(|text| Prefs::read(&text).ok()).unwrap_or_default()
    }

    /// Not being able to save these isn't worth interrupting anyone for.
    pub fn save(&self) {
        if let Some(path) = path(NAME)
            && let Some(dir) = path.parent()
            && std::fs::create_dir_all(dir).is_ok()
        {
            let _ = std::fs::write(&path, self.write());
        }
    }

    fn read(text: &str) -> json::Result<Prefs> {
        let mut f = Fields::new(json::parse(text)?)?;
        let old = Prefs::default();
        // A layout that can't be read shouldn't lose the other settings.
        let mut workspaces = f.optional("workspaces").and_then(|v| Workspaces::read(v).ok()).unwrap_or(old.workspaces);
        // Before there were workspaces, only the graph could be hidden.
        if !f.read_or("showGraph", true, |v| v.as_bool())? {
            workspaces.layout().close(&[Panel::Graph]);
        }
        Ok(Prefs {
            workspaces,
            organize: f.read_or("organizeGraph", old.organize, |v| v.as_bool())?,
            hide_inactive: f.read_or("hideInactive", old.hide_inactive, |v| v.as_bool())?,
            scrub: f.read_or("scrubSound", old.scrub, |v| v.as_bool())?,
            info: f.read_or("drawingName", old.info, |v| v.as_bool())?,
            recent: f.read_or("recent", vec![], |v| json::list(&v, |p| p.as_str().map(PathBuf::from)))?,
            rhubarb: f.read_or("rhubarb", None, |v| v.as_str().map(|p| Some(p.into())))?,
            timeline: f.read_or("timeline", old.timeline, read_shows)?,
            onion: f.read_or("onionSkin", old.onion, read_onion)?,
            favorites: f.read_or("favoriteNodes", BTreeSet::new(), |v| Ok(json::list(&v, |p| p.as_str().map(String::from))?.into_iter().collect()))?,
            brushes: Kept {
                // One that can't be read shouldn't lose the others.
                own: f.read_or("brushes", vec![], |v| Ok(json::list(&v, |b| Ok(Own::read(b.clone()).ok()))?.into_iter().flatten().collect()))?,
                favorites: f.read_or("favoriteBrushes", BTreeSet::new(), |v| Ok(json::list(&v, |p| p.as_str().map(String::from))?.into_iter().collect()))?,
            },
            learned: f.read_or("learned", old.learned, |v| v.as_bool())?,
            color_squares: f.read_or("colorSquares", old.color_squares, |v| v.as_bool())?,
            options: f.read_or("show", old.options, |v| Fields::new(v)?.rest().into_iter().map(|(name, on)| Ok((name, on.as_bool()?))).collect())?,
        })
    }

    fn write(&self) -> String {
        let all = [("organizeGraph", self.organize), ("hideInactive", self.hide_inactive), ("scrubSound", self.scrub), ("drawingName", self.info), ("colorSquares", self.color_squares), ("learned", self.learned)];
        let mut all = switches(&all);
        all.push(("workspaces".into(), self.workspaces.write()));
        all.push(("recent".into(), Value::Array(self.recent.iter().filter_map(|p| p.to_str()).map(Value::text).collect())));
        all.extend(self.rhubarb.as_ref().and_then(|p| Some(("rhubarb".into(), Value::text(p.to_str()?)))));
        let Shows { rates, markers, layer_onion, keys, reserve } = self.timeline;
        let shows = switches(&[("frameRates", rates), ("onionMarkers", markers), ("onionOnLayers", layer_onion), ("keyframeRows", keys), ("keepRoom", reserve)]);
        all.push(("timeline".into(), Value::Object(shows)));
        let o = &self.onion;
        let mut onion = switches(&[("on", o.on), ("onlyLayer", o.only_layer)]);
        let numbers = |list: &[i32]| Value::Array(list.iter().map(|n| Value::int((*n).into())).collect());
        onion.push(("relative".into(), numbers(&o.relative.iter().map(|m| m.at).collect::<Vec<_>>())));
        // On its own, so that versions without it can read the rest.
        let set = |m: &Marker| Some(Value::Array(vec![Value::int(m.at.into()), Value::float(m.opacity?)]));
        onion.push(("relativeOpacity".into(), Value::Array(o.relative.iter().filter_map(set).collect())));
        onion.push(("opacity".into(), Value::float(o.opacity)));
        onion.push(("before".into(), numbers(&o.before.map(i32::from))));
        onion.push(("after".into(), numbers(&o.after.map(i32::from))));
        all.push(("onionSkin".into(), Value::Object(onion)));
        all.push(("favoriteNodes".into(), Value::Array(self.favorites.iter().map(Value::text).collect())));
        all.push(("brushes".into(), Value::Array(self.brushes.own.iter().map(Own::write).collect())));
        all.push(("favoriteBrushes".into(), Value::Array(self.brushes.favorites.iter().map(Value::text).collect())));
        all.push(("show".into(), Value::Object(self.options.iter().map(|(name, on)| (name.clone(), Value::Bool(*on))).collect())));
        json::write(&Value::Object(all))
    }
}

fn switches(all: &[(&str, bool)]) -> Object {
    all.iter().map(|(name, on)| (name.to_string(), Value::Bool(*on))).collect()
}

fn read_shows(v: Value) -> json::Result<Shows> {
    let (mut f, old) = (Fields::new(v)?, Shows::default());
    Ok(Shows {
        rates: f.read_or("frameRates", old.rates, |v| v.as_bool())?,
        markers: f.read_or("onionMarkers", old.markers, |v| v.as_bool())?,
        layer_onion: f.read_or("onionOnLayers", old.layer_onion, |v| v.as_bool())?,
        keys: f.read_or("keyframeRows", old.keys, |v| v.as_bool())?,
        reserve: f.read_or("keepRoom", old.reserve, |v| v.as_bool())?,
    })
}

fn read_onion(v: Value) -> json::Result<onion::Settings> {
    let (mut f, old) = (Fields::new(v)?, onion::Settings::default());
    let color = |v: Value| -> json::Result<[u8; 3]> {
        let all: Vec<i32> = json::list(&v, |n| n.as_int())?;
        all.iter().map(|n| (*n).clamp(0, 255) as u8).collect::<Vec<_>>().try_into().or_else(|_| json::err("expected three numbers"))
    };
    let mut relative = f.read_or("relative", old.relative, |v| json::list(&v, |n| n.as_int().map(Marker::new)))?;
    relative.retain(|m| m.at != 0 && m.at.abs() <= onion::FAR);
    relative.sort_by_key(|m| m.at);
    relative.dedup_by_key(|m| m.at);
    let pair = |v: &Value| match v.as_array()? {
        [at, opacity] => Ok((at.as_int::<i32>()?, opacity.as_float()?.clamp(0.0, 1.0))),
        _ => json::err("expected a distance and an opacity"),
    };
    for (at, opacity) in f.read_or("relativeOpacity", vec![], |v| json::list(&v, pair))? {
        relative.iter_mut().filter(|m| m.at == at).for_each(|m| m.opacity = Some(opacity));
    }
    Ok(onion::Settings {
        on: f.read_or("on", old.on, |v| v.as_bool())?,
        only_layer: f.read_or("onlyLayer", old.only_layer, |v| v.as_bool())?,
        relative,
        opacity: f.read_or("opacity", old.opacity, |v| v.as_float())?.clamp(0.0, 100.0),
        before: f.read_or("before", old.before, color)?,
        after: f.read_or("after", old.after, color)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_and_missing_ones_are_the_default() {
        let onion = onion::Settings { on: true, only_layer: true, relative: vec![Marker { at: -5, opacity: Some(0.25) }, Marker::new(2)], opacity: 30.0, before: [1, 2, 3], after: [4, 5, 255] };
        let timeline = Shows { rates: true, markers: false, layer_onion: false, keys: false, reserve: true };
        let own = Own { kind: "core.stroke".into(), tool: "brush".into(), name: "Mine".into(), values: vec![("size".into(), Value::float(3.0))] };
        let brushes = Kept { own: vec![own], favorites: ["Charcoal".to_string()].into() };
        let options = [("acme.guides".to_string(), false)].into();
        let mut workspaces = Workspaces::default();
        workspaces.layout().close(&[Panel::Graph]);
        assert_eq!(Prefs::read("{ \"showGraph\": false }").unwrap().workspaces, workspaces);
        assert_eq!(Prefs::read("{ \"workspaces\": 3 }"), Ok(Prefs::default()));
        workspaces.add("Mine");
        let prefs = Prefs { workspaces, organize: true, hide_inactive: true, scrub: false, info: false, recent: vec!["/a/b".into()], rhubarb: Some("/r/rhubarb".into()), timeline, onion, favorites: ["core.blur".to_string()].into(), brushes, learned: true, color_squares: true, options };
        assert_eq!(Prefs::read(&prefs.write()), Ok(prefs));
        assert_eq!(Prefs::read("{ \"organizeGraph\": true }"), Ok(Prefs { organize: true, ..Prefs::default() }));
        assert!(Prefs::read("nonsense").is_err());
    }
}
