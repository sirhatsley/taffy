//! Reading and writing project folders.

use crate::json::{self, Fields, Object, Value};
use crate::record::*;
use crate::scene::{Scene, SceneInfo, Table};
use crate::validate::{Problem, validate, validate_cel};
use crate::{Id, Preset, Presets, Project};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fmt, fs, io};

/// The newest file version this program can read and write.
/// Format 2 added composite nodes, and format 3 gave effects one input. In format
/// 6, wires go from node to node instead of from layer to layer. See [`upgrade`](crate::commands::upgrade).
/// Format 4 added pegs, color pickers, and wires for values. Format 7 added
/// keyframes with handles or a formula, and an order for a composite's inputs. Since
/// format 9, a group can be only in the graph, among the nodes of the group around it.
/// In format 11, a sketch is a Brush node with a switch, and no longer a type of its own.
/// Format 10 is for Hold nodes, which are on a branch of their own.
pub const VERSION: u32 = 11;

#[derive(Debug)]
pub enum Error {
    Io(PathBuf, io::Error),
    Format(PathBuf, String),
    /// Made by a newer program. Opening it could lose data.
    TooNew(PathBuf, u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(path, e) => write!(f, "{}: {e}", path.display()),
            Error::Format(path, e) => write!(f, "{}: {e}", path.display()),
            Error::TooNew(path, v) => write!(f, "{}: made by a newer version (format {v})", path.display()),
        }
    }
}
impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Something loaded, along with problems that didn't prevent loading it.
#[derive(Debug)]
pub struct Loaded<T> {
    pub value: T,
    pub problems: Vec<Problem>,
}

fn scene_dir(project: &Path, scene: &Id) -> PathBuf {
    project.join("scenes").join(scene.as_str())
}
fn cel_path(project: &Path, scene: &Id, cel: &Id) -> PathBuf {
    scene_dir(project, scene).join("cels").join(format!("{cel}.json"))
}

/// Also returns the version of the file.
fn read_file(path: &Path, format: &str) -> Result<(Value, u32)> {
    let text = fs::read_to_string(path).map_err(|e| Error::Io(path.into(), e))?;
    let bad = |e: json::Error| Error::Format(path.into(), e.0);
    let mut f = json::parse(&text).and_then(Fields::new).map_err(bad)?;
    let found = f.string("format").map_err(bad)?;
    if found != format {
        return Err(Error::Format(path.into(), format!("expected a {format} file, found {found}")));
    }
    let version: u32 = f.read("version", |v| v.as_int()).map_err(bad)?;
    if version > VERSION {
        return Err(Error::TooNew(path.into(), version));
    }
    Ok((Value::Object(f.rest()), version))
}

/// Writes to a temporary file first, so an interruption can't leave half a file.
/// Unchanged files are left alone.
fn write_file(path: &Path, format: &str, id: Option<&Id>, value: Value) -> Result<()> {
    let mut file: Object =
        vec![("format".into(), Value::text(format)), ("version".into(), Value::int(VERSION.into()))];
    file.extend(id.map(|id| ("id".into(), Value::id(id))));
    file.extend(value.into_object().expect("records are objects"));
    let text = json::write(&Value::Object(file));

    let io = |e| Error::Io(path.into(), e);
    if fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    fs::create_dir_all(path.parent().expect("files are inside the project")).map_err(io)?;
    let temporary = path.with_extension("json.tmp");
    let mut out = fs::File::create(&temporary).map_err(io)?;
    out.write_all(text.as_bytes()).and_then(|_| out.sync_all()).map_err(io)?;
    drop(out);
    fs::rename(&temporary, path).map_err(io)
}

/// Reads a file whose ID must match its name.
fn read_named<T: Record>(path: &Path, format: &str, id: &Id) -> Result<T> {
    Ok(read_versioned(path, format, id)?.0)
}

fn read_versioned<T: Record>(path: &Path, format: &str, id: &Id) -> Result<(T, u32)> {
    let bad = |e: json::Error| Error::Format(path.into(), e.0);
    let (value, version) = read_file(path, format)?;
    let mut f = Fields::new(value).map_err(bad)?;
    let found = f.read("id", |v| v.as_id()).map_err(bad)?;
    if found != *id {
        return Err(Error::Format(path.into(), format!("contains {found} instead of {id}")));
    }
    Ok((T::read(Value::Object(f.rest())).map_err(bad)?, version))
}

pub fn save_project(dir: &Path, project: &Project) -> Result<()> {
    for (id, model) in &project.color_models {
        let path = dir.join("color-models").join(format!("{id}.json"));
        write_file(&path, "studio.colorModel", Some(id), model.write())?;
    }
    write_file(&dir.join("project.json"), "studio.project", None, project.write())
}

/// Deletes a group of named colors. It's fine if it was never saved.
pub fn remove_color_model(dir: &Path, id: &Id) -> Result<()> {
    let path = dir.join("color-models").join(format!("{id}.json"));
    match fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(Error::Io(path, e)),
        _ => Ok(()),
    }
}

pub fn load_project(dir: &Path) -> Result<Loaded<Project>> {
    let path = dir.join("project.json");
    let mut project = Project::read(read_file(&path, "studio.project")?.0).map_err(|e| Error::Format(path, e.0))?;
    let mut problems = vec![];
    let models = dir.join("color-models");
    if models.is_dir() {
        for entry in fs::read_dir(&models).map_err(|e| Error::Io(models.clone(), e))? {
            let path = entry.map_err(|e| Error::Io(models.clone(), e))?.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()).and_then(Id::parse) else {
                problems.push(Problem::new(path.display(), "the file name is not a valid ID"));
                continue;
            };
            match read_named(&path, "studio.colorModel", &id) {
                Ok(model) => drop(project.color_models.insert(id, model)),
                Err(e) => problems.push(Problem::new(id, e.to_string())),
            }
        }
    }
    problems.sort();
    Ok(Loaded { value: project, problems })
}

/// Reads the project's node group presets.
pub fn load_presets(dir: &Path) -> Loaded<Presets> {
    let (mut value, mut problems) = (Presets::new(), vec![]);
    let files = fs::read_dir(dir.join("presets")).into_iter().flatten().filter_map(|e| Some(e.ok()?.path()));
    for path in files.filter(|p| p.extension().is_some_and(|e| e == "json")) {
        let Some(id) = path.file_stem().and_then(|s| s.to_str()).and_then(Id::parse) else {
            problems.push(Problem::new(path.display(), "the file name is not a valid ID"));
            continue;
        };
        match read_named::<Preset>(&path, "studio.preset", &id) {
            Ok(preset) => drop(value.insert(id, Arc::new(preset))),
            Err(e) => problems.push(Problem::new(id, e.to_string())),
        }
    }
    problems.sort();
    Loaded { value, problems }
}

pub fn save_preset(dir: &Path, id: &Id, preset: &Preset) -> Result<()> {
    write_file(&dir.join("presets").join(format!("{id}.json")), "studio.preset", Some(id), preset.write())
}

pub fn remove_preset(dir: &Path, id: &Id) -> Result<()> {
    let path = dir.join("presets").join(format!("{id}.json"));
    fs::remove_file(&path).map_err(|e| Error::Io(path, e))
}

/// Saves a scene. `saved` is the version last loaded from or saved to this
/// folder, if any; cels that haven't changed since then are skipped.
pub fn save_scene(dir: &Path, scene: &Scene, saved: Option<&Scene>) -> Result<()> {
    // Cels go first, so scene.json never refers to a file that isn't there yet.
    for (id, cel) in scene.cels.iter() {
        let unchanged = saved.and_then(|s| s.cels.get(id)).is_some_and(|old| Arc::ptr_eq(old, cel));
        if let Some(art) = &cel.art
            && !unchanged
        {
            write_file(&cel_path(dir, &scene.info.id, id), "studio.cel", Some(id), art.write())?;
        }
    }

    let info = &scene.info;
    let mut settings: Object = vec![("length".into(), Value::int(info.length.into()))];
    if !info.rates.is_empty() {
        let pair = |(from, step): &(i32, i32)| Value::Array(vec![Value::int((*from).into()), Value::int((*step).into())]);
        settings.push(("rates".into(), Value::Array(info.rates.iter().map(pair).collect())));
    }
    settings.extend(info.settings.iter().cloned());
    let mut out: Object =
        vec![("name".into(), Value::text(&info.name)), ("settings".into(), Value::Object(settings))];
    fn table<T: Record>(out: &mut Object, key: &str, table: &Table<T>) {
        let records = table.iter().map(|(id, r)| (id.to_string(), r.write())).collect();
        out.push((key.into(), Value::Object(records)));
    }
    table(&mut out, "nodes", &scene.nodes);
    table(&mut out, "wires", &scene.wires);
    table(&mut out, "groups", &scene.groups);
    table(&mut out, "layers", &scene.layers);
    table(&mut out, "blocks", &scene.blocks);
    table(&mut out, "drawings", &scene.drawings);
    table(&mut out, "cels", &scene.cels);
    out.extend(info.extra.iter().cloned());
    write_file(&scene_dir(dir, &info.id).join("scene.json"), "studio.scene", Some(&info.id), Value::Object(out))
}

/// What a scene is called, without reading its drawings.
pub fn scene_name(dir: &Path, id: &Id) -> Result<String> {
    let path = scene_dir(dir, id).join("scene.json");
    let mut fields = Fields::new(read_file(&path, "studio.scene")?.0).map_err(|e| Error::Format(path.clone(), e.0))?;
    fields.string("name").map_err(|e| Error::Format(path, e.0))
}

pub fn load_scene(dir: &Path, id: &Id) -> Result<Loaded<Scene>> {
    let path = scene_dir(dir, id).join("scene.json");
    let (raw, version) = read_versioned::<RawScene>(&path, "studio.scene", id)?;
    let mut scene = raw.0.with(&crate::commands::upgrade(&raw.0, version));
    Arc::make_mut(&mut scene.info).id = id.clone();

    // A cel that can't be read is reported, and the rest of the scene still opens.
    let mut problems = vec![];
    for (cel_id, cel) in Arc::make_mut(&mut scene.cels) {
        match read_named(&cel_path(dir, id, cel_id), "studio.cel", cel_id) {
            Ok(art) => Arc::make_mut(cel).art = Some(art),
            Err(e) => problems.push(Problem::new(cel_id, e.to_string())),
        }
    }
    problems.extend(validate(&scene));
    problems.extend(scene.cels.iter().filter_map(|(id, cel)| validate_cel(id, cel)));
    Ok(Loaded { value: scene, problems })
}

/// `scene.json` without its ID or any art.
struct RawScene(Scene);

impl Record for RawScene {
    fn read(value: Value) -> json::Result<Self> {
        fn table<T: Record>(f: &mut Fields, key: &str) -> json::Result<Table<T>> {
            f.read_or(key, Table::default(), |v| {
                let mut out = BTreeMap::new();
                for (id, record) in v.into_object()? {
                    let name = id.clone();
                    let id = Value::text(id).as_id()?;
                    let record = T::read(record).map_err(|e| json::Error(format!("{name}: {e}")))?;
                    out.insert(id, Arc::new(record));
                }
                Ok(Arc::new(out))
            })
        }
        let mut f = Fields::new(value)?;
        let name = f.string("name")?;
        let (length, rates, settings) = f.read("settings", |v| {
            let mut s = Fields::new(v)?;
            let rates = s.read_or("rates", vec![], |v| {
                json::list(&v, |pair| match pair.as_array()? {
                    [from, step] => Ok((from.as_int()?, step.as_int()?)),
                    _ => json::err("expected [frame, step]"),
                })
            })?;
            Ok((s.read("length", |v| v.as_int())?, rates, s.rest()))
        })?;
        let mut scene = Scene::empty(SceneInfo { id: Id::root(), name, length, rates, settings, extra: vec![] });
        scene.nodes = table(&mut f, "nodes")?;
        scene.wires = table(&mut f, "wires")?;
        scene.groups = table(&mut f, "groups")?;
        scene.layers = table(&mut f, "layers")?;
        scene.blocks = table(&mut f, "blocks")?;
        scene.drawings = table(&mut f, "drawings")?;
        scene.cels = table(&mut f, "cels")?;
        Arc::make_mut(&mut scene.info).extra = f.rest();
        Ok(RawScene(scene))
    }
    fn write(&self) -> Value {
        unreachable!("scenes are written by save_scene")
    }
}
