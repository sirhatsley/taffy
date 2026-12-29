//! The sound files of a project, read in the background.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use studio_model::Id;
use studio_sound::Audio;

/// The kinds of files that can be read.
pub const KINDS: &[&str] = &["wav", "mp3", "ogg", "flac", "m4a", "aac", "aif", "aiff"];

enum State {
    Reading(mpsc::Receiver<Result<Audio, String>>),
    Ready(Arc<Audio>),
    Failed(String),
}

/// A file that goes on the timeline when it has been read, since only then its
/// length is known.
pub struct Wish {
    pub file: String,
    pub name: String,
    pub layer: Option<Id>,
    pub frame: i32,
}

#[derive(Default)]
pub struct Sounds {
    dir: PathBuf,
    files: BTreeMap<String, State>,
    wishes: Vec<Wish>,
    /// Changes whenever a file has been read.
    pub version: u64,
}

impl Sounds {
    pub fn new(dir: &Path) -> Sounds {
        Sounds { dir: dir.into(), ..Sounds::default() }
    }

    /// Starts reading a file, unless that was done. `done` is called on another
    /// thread.
    pub fn need(&mut self, file: &str, done: impl FnOnce() + Send + 'static) {
        if self.files.contains_key(file) {
            return;
        }
        let (send, receive) = mpsc::channel();
        // Only files of the project, whatever the scene says.
        let inside = Path::new(file).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        let path = self.dir.join(file);
        if !inside {
            self.files.insert(file.into(), State::Failed(format!("\"{file}\" isn't in the project folder")));
            return;
        }
        std::thread::spawn(move || {
            let _ = send.send(Audio::open(&path));
            done();
        });
        self.files.insert(file.into(), State::Reading(receive));
    }

    /// Takes in what has been read since the last time.
    pub fn collect(&mut self) {
        for state in self.files.values_mut() {
            if let State::Reading(from) = state {
                *state = match from.try_recv() {
                    Ok(Ok(audio)) => State::Ready(Arc::new(audio)),
                    Ok(Err(e)) => State::Failed(e),
                    Err(mpsc::TryRecvError::Disconnected) => State::Failed("A sound file could not be read".into()),
                    Err(mpsc::TryRecvError::Empty) => continue,
                };
                self.version += 1;
            }
        }
    }

    pub fn get(&self, file: &str) -> Option<Arc<Audio>> {
        match self.files.get(file)? {
            State::Ready(audio) => Some(audio.clone()),
            _ => None,
        }
    }
    pub fn all(&self) -> BTreeMap<String, Arc<Audio>> {
        self.files.keys().filter_map(|file| Some((file.clone(), self.get(file)?))).collect()
    }
    pub fn reading(&self) -> bool {
        self.files.values().any(|s| matches!(s, State::Reading(_)))
    }
    pub fn problems(&self) -> impl Iterator<Item = &String> {
        self.files.values().filter_map(|s| if let State::Failed(e) = s { Some(e) } else { None })
    }

    /// Copies a file into the project, to put on the timeline once it is read. A
    /// file with the same content isn't copied again.
    pub fn import(&mut self, from: &Path, layer: Option<Id>, frame: i32) -> Result<(), String> {
        let title = from.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let kind = from.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        if !KINDS.contains(&&*kind) {
            return Err(format!("\"{title}.{kind}\" isn't a sound file that can be read"));
        }
        let bad = |e: std::io::Error| format!("\"{title}\" could not be copied into the project: {e}");
        let content = std::fs::read(from).map_err(bad)?;
        // Any system can have these names.
        let plain: String = title.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
        let plain = if plain.trim().is_empty() { "sound" } else { plain.trim() };
        std::fs::create_dir_all(self.dir.join("sounds")).map_err(bad)?;
        for n in 1.. {
            let name = if n == 1 { format!("{plain}.{kind}") } else { format!("{plain} {n}.{kind}") };
            let (file, path) = (format!("sounds/{name}"), self.dir.join("sounds").join(&name));
            if !path.exists() {
                std::fs::write(&path, &content).map_err(bad)?;
                self.files.remove(&file);
            } else if std::fs::read(&path).map_err(bad)? != content {
                continue;
            }
            self.wishes.push(Wish { file, name: title, layer, frame });
            return Ok(());
        }
        unreachable!("there is always another number")
    }

    /// The imported files that nobody has asked to be read, and the ones that are
    /// ready to be placed.
    pub fn wanted(&self) -> Vec<String> {
        self.wishes.iter().map(|w| w.file.clone()).collect()
    }
    pub fn placeable(&mut self) -> Vec<(Wish, Result<Arc<Audio>, String>)> {
        let (ready, waiting) = std::mem::take(&mut self.wishes).into_iter().partition(|w| matches!(self.files.get(&w.file), Some(State::Ready(_) | State::Failed(_))));
        self.wishes = waiting;
        let ready: Vec<Wish> = ready;
        ready
            .into_iter()
            .map(|w| {
                let result = match &self.files[&w.file] {
                    State::Ready(audio) => Ok(audio.clone()),
                    State::Failed(e) => Err(e.clone()),
                    State::Reading(_) => Err(String::new()),
                };
                (w, result)
            })
            .collect()
    }
}
