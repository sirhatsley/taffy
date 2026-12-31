//! The plugins that are installed for this user.

use crate::manifest::Version;
use crate::package::Package;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use studio_compiler::Registry;
use studio_model::json::{self, Fields, Value};
use studio_model::{Scene, is_plugin_id, plugin_of};

const STATE: &str = "plugins.json";

/// Where plugins are installed, unless the system has no place for that.
pub fn folder() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or(var("HOME").map(|h| h.join(".local/share")))
    };
    Some(dir?.join("Taffy").join("plugins"))
}

/// A plugin in the list.
#[derive(Clone, Debug)]
pub struct Installed {
    pub id: String,
    /// The author's own folder, which is used as it is and read again when something
    /// in it changes. Otherwise it was copied.
    pub linked: Option<PathBuf>,
    /// Whether the user wants it.
    pub on: bool,
    /// What is used. For a linked plugin with a mistake, this is how it was before.
    pub package: Option<Package>,
    /// Why it can't be used as it is now.
    pub problem: Option<String>,
    seen: Seen,
}

/// When files were changed, and their sizes.
type Seen = BTreeMap<PathBuf, Option<(SystemTime, u64)>>;

impl Installed {
    pub fn name(&self) -> &str {
        self.package.as_ref().map_or(&self.id, |p| &p.about.name)
    }

    fn read(id: String, dir: &Path, linked: bool, on: bool) -> Installed {
        let mut new = Installed { id, linked: linked.then(|| dir.into()), on, package: None, problem: None, seen: Seen::new() };
        new.look(dir);
        new
    }

    fn look(&mut self, dir: &Path) {
        // First, so that a change while reading is noticed the next time.
        let manifest = stamps(dir, [&crate::package::MANIFEST.to_string()].into_iter());
        let read = Package::read(dir).and_then(|p| {
            if p.about.id == self.id { Ok(p) } else { Err(format!("it calls itself \"{}\" and not \"{}\"", p.about.id, self.id)) }
        });
        match read {
            Ok(package) => {
                self.seen = stamps(dir, package.watched());
                (self.package, self.problem) = (Some(package), None);
            }
            Err(e) => {
                // Whatever was wrong, any of the files may be what gets corrected.
                self.seen.iter_mut().for_each(|(path, was)| *was = stamp(path));
                self.seen.extend(manifest);
                self.seen.extend(shaders(dir));
                self.problem = Some(e);
            }
        }
    }

    fn changed(&self) -> bool {
        self.seen.iter().any(|(path, was)| stamp(path) != *was)
    }
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let info = std::fs::metadata(path).ok()?;
    Some((info.modified().ok()?, info.len()))
}
fn stamps<'a>(dir: &Path, names: impl Iterator<Item = &'a String>) -> Seen {
    names.map(|n| dir.join(n)).map(|p| (p.clone(), stamp(&p))).collect()
}
/// The shaders that a plugin names, even if it can't be read otherwise.
fn shaders(dir: &Path) -> Seen {
    let text = std::fs::read_to_string(dir.join(crate::package::MANIFEST)).unwrap_or_default();
    let named: Vec<String> = text.split('"').filter(|t| t.ends_with(".wgsl")).map(String::from).collect();
    stamps(dir, named.iter())
}

/// What installing a plugin does to the one that is there.
#[derive(Clone, Debug, PartialEq)]
pub enum Replaces {
    Nothing,
    /// The version that is there, if that can be read, and the types of nodes that
    /// would be gone. Scenes that have them would no longer show them.
    Installed { version: Option<Version>, gone: Vec<String> },
}

/// The plugins of this user.
pub struct Plugins {
    /// `None` if there is no place for them, or for tests.
    dir: Option<PathBuf>,
    all: Vec<Installed>,
}

impl Plugins {
    /// Reads what is installed. One that is broken stays in the list, and says why.
    pub fn load(dir: Option<PathBuf>) -> Plugins {
        let mut plugins = Plugins { dir, all: vec![] };
        let Some(dir) = &plugins.dir else { return plugins };
        let (off, linked) = read_state(dir);
        // The program may have been stopped while it replaced one.
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().into_string().unwrap_or_default();
            if let Some(id) = name.strip_prefix(".old-").filter(|id| !dir.join(id).exists()) {
                let _ = std::fs::rename(entry.path(), dir.join(id));
            }
        }
        let folders = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().is_dir());
        let ids = folders.filter_map(|e| e.file_name().into_string().ok()).filter(|n| is_plugin_id(n));
        let mut all: Vec<Installed> = ids.map(|id| Installed::read(id.clone(), &dir.join(&id), false, !off.contains(&id))).collect();
        for (id, path) in linked {
            if !all.iter().any(|p| p.id == id) {
                all.push(Installed::read(id.clone(), &path, true, !off.contains(&id)));
            }
        }
        plugins.all = all;
        plugins.sort();
        plugins
    }

    pub fn all(&self) -> &[Installed] {
        &self.all
    }
    pub fn get(&self, id: &str) -> Option<&Installed> {
        self.all.iter().find(|p| p.id == id)
    }
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// The built-in nodes, and those of the plugins that are on.
    pub fn registry(&self) -> Registry {
        let mut registry = Registry::builtin();
        for package in self.all.iter().filter(|p| p.on).filter_map(|p| p.package.as_ref()) {
            // It was checked, and IDs differ. Without it, its nodes count as missing.
            let _ = package.add_to(&mut registry);
        }
        registry
    }

    /// What installing a plugin would replace.
    pub fn replaces(&self, new: &Package) -> Replaces {
        let Some(old) = self.get(&new.about.id) else { return Replaces::Nothing };
        let types = new.types();
        let gone = old.package.iter().flat_map(|p| p.types()).filter(|t| !types.contains(t)).map(|(id, version)| format!("{id} (version {version})")).collect();
        Replaces::Installed { version: old.package.as_ref().map(|p| p.about.version), gone }
    }

    /// Copies a plugin to where they are kept, and turns it on. Another version of it
    /// is replaced, but only once the new one is there completely.
    pub fn install(&mut self, package: &Package) -> Result<(), String> {
        let id = package.about.id.clone();
        if self.get(&id).is_some_and(|p| p.linked.is_some()) {
            return Err(format!("\"{id}\" is used from your own folder. Remove it from the list first"));
        }
        let dir = self.place()?;
        let [new, old, to] = [dir.join(format!(".new-{id}")), dir.join(format!(".old-{id}")), dir.join(&id)];
        let failed = |e: std::io::Error| format!("The plugin could not be installed: {e}");
        for left in [&new, &old] {
            remove(left).map_err(failed)?;
        }
        std::fs::create_dir_all(&new).and_then(|()| package.unpack(&new)).map_err(failed)?;
        let was = to.exists();
        if was {
            std::fs::rename(&to, &old).map_err(failed)?;
        }
        if let Err(e) = std::fs::rename(&new, &to) {
            if was {
                let _ = std::fs::rename(&old, &to);
            }
            return Err(failed(e));
        }
        // If this fails, it is tried again the next time.
        let _ = remove(&old);
        self.put(Installed::read(id, &to, false, true));
        self.save()
    }

    /// Uses a plugin from the folder where its author works on it.
    pub fn link(&mut self, path: &Path) -> Result<(), String> {
        let path = if path.is_file() { path.parent().unwrap_or(path) } else { path };
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        // One with a mistake can't be added, since its ID isn't certain.
        let package = Package::read(&path)?;
        let id = package.about.id;
        if self.get(&id).is_some_and(|p| p.linked.is_none()) {
            return Err(format!("\"{id}\" is installed already. Remove it first, to use the one in this folder"));
        }
        self.place()?;
        self.put(Installed::read(id, &path, true, true));
        self.save()
    }

    pub fn set_on(&mut self, id: &str, on: bool) -> Result<(), String> {
        self.all.iter_mut().filter(|p| p.id == id).for_each(|p| p.on = on);
        self.save()
    }

    /// Takes a plugin away. The folder of a linked one stays as it is.
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let Some(at) = self.all.iter().position(|p| p.id == id) else { return Ok(()) };
        if self.all[at].linked.is_none() {
            let dir = self.place()?;
            // Renamed first, so that it is gone completely or not at all.
            let gone = dir.join(format!(".gone-{id}"));
            let done = remove(&gone).and_then(|()| std::fs::rename(dir.join(id), &gone));
            done.map_err(|e| format!("The plugin could not be removed: {e}"))?;
            let _ = remove(&gone);
        }
        self.all.remove(at);
        self.save()
    }

    /// Reads linked plugins again if their files changed. Returns the ones that did.
    pub fn refresh(&mut self) -> Vec<String> {
        let mut out = vec![];
        for plugin in &mut self.all {
            if let Some(dir) = plugin.linked.clone().filter(|_| plugin.changed()) {
                plugin.look(&dir);
                out.push(plugin.id.clone());
            }
        }
        if !out.is_empty() {
            self.sort();
        }
        out
    }

    fn put(&mut self, new: Installed) {
        self.all.retain(|p| p.id != new.id);
        self.all.push(new);
        self.sort();
    }
    fn sort(&mut self) {
        self.all.sort_by_key(|p| (p.name().to_lowercase(), p.id.clone()));
    }

    fn place(&self) -> Result<PathBuf, String> {
        let dir = self.dir.clone().ok_or("There is no place to keep plugins on this computer")?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(dir)
    }

    fn save(&self) -> Result<(), String> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let off = self.all.iter().filter(|p| !p.on).map(|p| Value::text(&p.id)).collect();
        let linked = self.all.iter().filter_map(|p| Some((p.id.clone(), Value::text(p.linked.as_ref()?.to_str()?)))).collect();
        let text = json::write(&Value::Object(vec![("off".into(), Value::Array(off)), ("linked".into(), Value::Object(linked))]));
        let unfinished = dir.join(".plugins.json");
        let written = std::fs::write(&unfinished, text).and_then(|()| std::fs::rename(&unfinished, dir.join(STATE)));
        written.map_err(|e| format!("What is turned on could not be saved: {e}"))
    }
}

/// Without this file, or with a damaged one, everything that is installed is on.
fn read_state(dir: &Path) -> (BTreeSet<String>, Vec<(String, PathBuf)>) {
    let read = || -> json::Result<_> {
        let text = std::fs::read_to_string(dir.join(STATE)).unwrap_or("{}".into());
        let mut f = Fields::new(json::parse(&text)?)?;
        let off = f.read_or("off", BTreeSet::new(), |v| Ok(json::list(&v, |i| i.as_str().map(String::from))?.into_iter().collect()))?;
        let linked = f.read_or("linked", vec![], |v| v.into_object()?.into_iter().map(|(id, p)| Ok((id, PathBuf::from(p.as_str()?)))).collect())?;
        Ok((off, linked))
    };
    read().unwrap_or_default()
}

fn remove(dir: &Path) -> std::io::Result<()> {
    if dir.exists() { std::fs::remove_dir_all(dir) } else { Ok(()) }
}

/// The types of nodes in a scene that aren't available, by the plugin they are from.
/// A type can be missing because its plugin is off, or has another version.
pub fn missing(scene: &Scene, registry: &Registry) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for node in scene.nodes.values().filter(|n| registry.get(&n.kind, n.kind_version).is_none()) {
        if let Some(plugin) = plugin_of(&node.kind) {
            let name = node.kind[plugin.len() + 1..].to_string();
            out.entry(plugin.into()).or_default().insert(if node.kind_version > 1 { format!("{name} (version {})", node.kind_version) } else { name });
        }
    }
    out
}
