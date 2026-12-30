//! The pictures of a project, read in the background.

use crate::ffmpeg::{NO_FFMPEG, Reader, find_ffmpeg};
use crate::read_picture;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};
use studio_compiler::{Clip, Found, Image, Media, Want};
use studio_model::files;

/// How much memory pictures can take up, in bytes.
const MOST: usize = 768 << 20;
/// How many files are read at once.
const READERS: usize = 4;
/// How many pictures of a series are read ahead, and frames of a video.
const AHEAD: usize = 12;
/// Frames ahead don't take up more than this.
const AHEAD_BYTES: usize = 200 << 20;
/// A video that is this many frames further on is read up to there. For more,
/// starting again there is quicker.
const SKIP: u32 = 48;
/// How long ffmpeg waits for more to do.
const IDLE: Duration = Duration::from_secs(5);

/// When a file was changed, and its size, to notice that it is a different one.
type Stamp = Option<(Option<SystemTime>, u64)>;

fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path).ok().map(|m| (m.modified().ok(), m.len()))
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    File(String),
    Frame(String, u32),
}

struct Kept {
    result: Result<Arc<Image>, String>,
    stamp: Stamp,
    /// The higher, the later it was used.
    used: u64,
}

struct Video {
    clip: Clip,
    /// The frame that is wanted.
    target: u32,
    /// How many frames there really are, once that is known.
    end: Option<u32>,
    failed: Option<String>,
    stamp: Stamp,
    /// Whether a thread takes care of it.
    running: bool,
}

#[derive(Default)]
struct State {
    kept: HashMap<Key, Kept>,
    bytes: usize,
    clock: u64,
    /// Files to read, the most urgent first. The ones that can wait come after.
    queue: VecDeque<String>,
    later: VecDeque<String>,
    busy: BTreeSet<String>,
    readers: usize,
    videos: BTreeMap<String, Video>,
    looking: bool,
    stopped: bool,
}

impl State {
    fn get(&mut self, key: &Key) -> Option<&Result<Arc<Image>, String>> {
        self.clock += 1;
        let kept = self.kept.get_mut(key)?;
        kept.used = self.clock;
        Some(&kept.result)
    }

    fn put(&mut self, key: Key, result: Result<Arc<Image>, String>, stamp: Stamp) {
        self.clock += 1;
        self.bytes += size(&result);
        if let Some(old) = self.kept.insert(key, Kept { result, stamp, used: self.clock }) {
            self.bytes -= size(&old.result);
        }
        while self.bytes > MOST {
            // Files that can't be read take up nothing.
            let oldest = self.kept.iter().filter(|(_, k)| k.result.is_ok() && k.used != self.clock).min_by_key(|(_, k)| k.used);
            let Some(key) = oldest.map(|(key, _)| key.clone()) else { return };
            self.remove(&key);
        }
    }

    fn remove(&mut self, key: &Key) {
        if let Some(old) = self.kept.remove(key) {
            self.bytes -= size(&old.result);
        }
    }

    fn forget_video(&mut self, file: &str) {
        let frames: Vec<Key> = self.kept.keys().filter(|k| matches!(k, Key::Frame(f, _) if f == file)).cloned().collect();
        frames.iter().for_each(|k| self.remove(k));
    }
}

fn size(result: &Result<Arc<Image>, String>) -> usize {
    result.as_ref().map_or(0, |i| i.pixels.len() * 4)
}

struct Shared {
    dir: PathBuf,
    state: Mutex<State>,
    /// Something was read, or there is something new to do.
    changed: Condvar,
    version: AtomicU64,
    wake: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Call after something new can show.
    fn news(&self) {
        self.version.fetch_add(1, Ordering::Relaxed);
        self.changed.notify_all();
        if let Some(wake) = &*self.wake.lock().unwrap_or_else(|e| e.into_inner()) {
            wake();
        }
    }
}

/// Finds the pictures of a project. Put it into a compiler with `set_media`.
pub struct Library {
    shared: Arc<Shared>,
    /// Whether to wait for files, for finished pictures.
    waits: bool,
}

impl Drop for Library {
    fn drop(&mut self) {
        self.shared.lock().stopped = true;
        self.shared.changed.notify_all();
    }
}

impl Library {
    /// For an editor: what isn't there yet comes later.
    pub fn new(project: &Path) -> Library {
        let shared = Shared { dir: project.into(), state: Mutex::default(), changed: Condvar::new(), version: AtomicU64::new(0), wake: Mutex::default() };
        Library { shared: Arc::new(shared), waits: false }
    }

    /// For finished pictures: every file is there when it is needed.
    pub fn waiting(project: &Path) -> Library {
        let mut library = Library::new(project);
        library.waits = true;
        library
    }

    /// Calls something on another thread whenever there is something new.
    pub fn on_news(&self, wake: impl Fn() + Send + 'static) {
        *self.shared.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(wake));
    }

    /// Changes whenever pictures can look different than before.
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Relaxed)
    }

    /// Reads files that will be needed at some point, while there is room.
    pub fn prepare<'a>(&self, files: impl IntoIterator<Item = &'a str>) {
        let mut state = self.shared.lock();
        state.later.clear();
        for file in files {
            if !state.kept.contains_key(&Key::File(file.into())) && !state.busy.contains(file) {
                state.later.push_back(file.into());
            }
        }
        self.start_readers(&mut state);
    }

    /// Looks for files that were changed, or are back, in the background. Call
    /// this every now and then.
    pub fn refresh(&self) {
        let mut state = self.shared.lock();
        if std::mem::replace(&mut state.looking, true) {
            return;
        }
        let known = state.kept.iter().filter_map(|(key, k)| if let Key::File(file) = key { Some((file.clone(), k.stamp)) } else { None });
        let known: Vec<(String, Stamp)> = known.collect();
        let videos: Vec<(String, Stamp, bool)> = state.videos.iter().map(|(file, v)| (file.clone(), v.stamp, v.failed.as_deref() == Some(NO_FFMPEG))).collect();
        drop(state);
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            for (file, before) in known {
                let Ok(path) = files::resolve(&shared.dir, &file) else { continue };
                let now = stamp(&path);
                if now == before {
                    continue;
                }
                let new = read_picture(&path).map(Arc::new);
                let mut state = shared.lock();
                let key = Key::File(file);
                // A file that is still being written can't be read yet, so the last
                // good one stays.
                match state.kept.get_mut(&key) {
                    Some(old) if new.is_err() && old.result.is_ok() && now.is_some() => old.stamp = now,
                    Some(_) => {
                        state.put(key, new, now);
                        drop(state);
                        shared.news();
                    }
                    None => {}
                }
            }
            for (file, before, no_ffmpeg) in videos {
                let Ok(path) = files::resolve(&shared.dir, &file) else { continue };
                if stamp(&path) == before && !(no_ffmpeg && find_ffmpeg().is_some()) {
                    continue;
                }
                let mut state = shared.lock();
                if let Some(video) = state.videos.get_mut(&file) {
                    // Its thread notices, and starts again.
                    (video.failed, video.end, video.stamp) = (None, None, stamp(&path));
                    state.forget_video(&file);
                    drop(state);
                    shared.news();
                }
            }
            shared.lock().looking = false;
        });
    }

    fn start_readers(&self, state: &mut State) {
        while state.readers < READERS.min(state.queue.len() + state.later.len() + state.busy.len()) {
            state.readers += 1;
            let shared = self.shared.clone();
            std::thread::spawn(move || read_files(&shared));
        }
    }

    /// What a file shows, and whether it has been read.
    fn file(&self, state: &mut State, file: &str) -> Option<Found> {
        Some(match state.get(&Key::File(file.into()))? {
            Ok(image) => Found::Ready(image.clone()),
            Err(e) => Found::Missing(e.clone()),
        })
    }

    /// Asks for a file, with the most urgent one last.
    fn ask(&self, state: &mut State, file: &str) {
        if state.busy.contains(file) || state.kept.contains_key(&Key::File(file.into())) {
            return;
        }
        state.queue.retain(|f| f != file);
        state.queue.push_front(file.into());
        // What was asked for long ago isn't needed anymore.
        state.queue.truncate(200);
    }

    fn look(&self, state: &mut State, want: &Want) -> Found {
        match want {
            Want::File(file) => {
                if let Some(found) = self.file(state, file) {
                    return found;
                }
                self.ask(state, file);
                self.start_readers(state);
                Found::Waiting(None)
            }
            Want::Series { folder, files, index } => {
                let Some(name) = files.get(*index) else { return Found::Waiting(None) };
                let path = |name: &str| format!("{folder}/{name}");
                let next = (1..AHEAD.min(files.len())).map(|i| files[(index + i) % files.len()]);
                // The one that shows now comes last, which is first in the queue.
                next.collect::<Vec<_>>().into_iter().rev().for_each(|f| self.ask(state, &path(f)));
                self.ask(state, &path(name));
                self.start_readers(state);
                if let Some(found) = self.file(state, &path(name)) {
                    return found;
                }
                // Until then, the last one before it stays.
                let before = (1..=AHEAD.min(*index)).find_map(|i| match self.file(state, &path(files[index - i]))? {
                    Found::Ready(image) => Some(image),
                    _ => None,
                });
                Found::Waiting(before)
            }
            Want::Video { file, clip, index } => self.video(state, file, clip, *index),
        }
    }

    fn video(&self, state: &mut State, file: &str, clip: &Clip, index: u32) -> Found {
        let path = match files::resolve(&self.shared.dir, file) {
            Ok(path) => path,
            Err(e) => return Found::Missing(e),
        };
        let new = || Video { clip: *clip, target: 0, end: None, failed: None, stamp: stamp(&path), running: false };
        let video = state.videos.entry(file.into()).or_insert_with(new);
        // The same file with another size or rate has other frames.
        let other = video.clip != *clip;
        if other {
            *video = Video { running: video.running, ..new() };
        }
        if let Some(e) = &video.failed {
            return Found::Missing(e.clone());
        }
        let last = video.end.unwrap_or(clip.frames).min(clip.frames).max(1) - 1;
        let index = index.min(last);
        let moved = std::mem::replace(&mut video.target, index) != index;
        if !std::mem::replace(&mut video.running, true) {
            let (shared, file) = (self.shared.clone(), file.to_string());
            std::thread::spawn(move || read_video(&shared, &file, &path));
        } else if moved || other {
            self.shared.changed.notify_all();
        }
        if other {
            state.forget_video(file);
        }
        if let Some(Ok(image)) = state.get(&Key::Frame(file.into(), index)) {
            return Found::Ready(image.clone());
        }
        // The nearest one that is there, so that nothing flickers.
        let near = state.kept.iter().filter_map(|(key, k)| match key {
            Key::Frame(f, i) if f == file => Some((i.abs_diff(index), k.result.as_ref().ok()?)),
            _ => None,
        });
        Found::Waiting(near.min_by_key(|n| n.0).map(|n| n.1.clone()))
    }
}

impl Media for Library {
    fn picture(&self, want: &Want) -> Found {
        let mut state = self.shared.lock();
        loop {
            match self.look(&mut state, want) {
                Found::Waiting(_) if self.waits => {
                    // In case something goes wrong with waking up.
                    let waited = self.shared.changed.wait_timeout(state, Duration::from_millis(500));
                    state = waited.unwrap_or_else(|e| e.into_inner()).0;
                }
                found => return found,
            }
        }
    }
}

/// Reads files until there are none left.
fn read_files(shared: &Shared) {
    loop {
        let mut state = shared.lock();
        // What can wait is only read while there is plenty of room.
        let next = state.queue.pop_front().or_else(|| if state.bytes < MOST / 2 { state.later.pop_front() } else { None });
        let Some(file) = next.filter(|_| !state.stopped) else {
            state.readers -= 1;
            return;
        };
        if state.kept.contains_key(&Key::File(file.clone())) || !state.busy.insert(file.clone()) {
            continue;
        }
        drop(state);
        let path = files::resolve(&shared.dir, &file);
        // Before reading, so that a change meanwhile is noticed.
        let stamp = path.as_ref().ok().and_then(|p| stamp(p));
        // A broken file shouldn't leave anyone waiting.
        let read = std::panic::catch_unwind(|| path.and_then(|p| read_picture(&p).map(Arc::new)));
        let read = read.unwrap_or_else(|_| Err(format!("{file} could not be read")));
        let mut state = shared.lock();
        state.busy.remove(&file);
        state.put(Key::File(file), read, stamp);
        drop(state);
        shared.news();
    }
}

/// Reads the frames that are wanted of a video, and the ones after them.
fn read_video(shared: &Shared, file: &str, path: &Path) {
    let ffmpeg = find_ffmpeg();
    let mut reader: Option<(Reader, Clip, Stamp)> = None;
    let mut last = 0;
    let mut state = shared.lock();
    loop {
        let stopped = state.stopped;
        let Some(video) = state.videos.get_mut(file).filter(|_| !stopped) else { return };
        let (clip, stamp) = (video.clip, video.stamp);
        let problem = if !path.is_file() {
            Some(format!("{} was not found", path.display()))
        } else if ffmpeg.is_none() {
            Some(NO_FFMPEG.to_string())
        } else {
            video.failed.clone()
        };
        if let Some(problem) = problem {
            // It starts again if the file is back.
            (video.failed, video.running) = (Some(problem), false);
            drop(state);
            return shared.news();
        }
        let target = video.target;
        let end = video.end.unwrap_or(clip.frames).max(1);
        let bytes = clip.size[0] as usize * clip.size[1] as usize * 4;
        let ahead = (AHEAD_BYTES / bytes.max(1)).clamp(2, AHEAD) as u32;
        let wanted = (target..target.saturating_add(ahead).min(end)).find(|i| !state.kept.contains_key(&Key::Frame(file.into(), *i)));
        let Some(wanted) = wanted else {
            let (next, waited) = shared.changed.wait_timeout(state, IDLE).unwrap_or_else(|e| e.into_inner());
            state = next;
            // Something else can have been read as well, so time alone doesn't count.
            let idle = waited.timed_out() && state.videos.get(file).is_some_and(|v| v.target == target);
            if idle {
                if let Some(video) = state.videos.get_mut(file) {
                    video.running = false;
                }
                return;
            }
            continue;
        };
        drop(state);

        // Going backwards, the ones before it are needed next.
        let from = if wanted < last { wanted.saturating_sub(ahead - 1) } else { wanted };
        last = wanted;
        let goes_on = reader.as_ref().is_some_and(|(r, c, s)| *c == clip && *s == stamp && r.next <= wanted && wanted - r.next <= SKIP);
        if !goes_on {
            // The old one ends first, since only so many files can be open.
            drop(reader.take());
            match Reader::start(ffmpeg.as_deref().expect("it was just checked"), path, &clip, from) {
                Ok(new) => reader = Some((new, clip, stamp)),
                Err(e) => {
                    state = shared.lock();
                    if let Some(video) = state.videos.get_mut(file) {
                        video.failed = Some(e);
                    }
                    continue;
                }
            }
        }
        let (from, frames) = reader.as_mut().map(|(r, ..)| (r.next, r.read())).expect("it was just started");
        state = shared.lock();
        // It may be about another file by now.
        let same = state.videos.get(file).is_some_and(|v| v.clip == clip && v.stamp == stamp);
        match frames {
            Some(pixels) if same => {
                let image = Image { name: file.into(), size: clip.size.map(|n| n as usize), pixels };
                state.put(Key::Frame(file.into(), from), Ok(Arc::new(image)), None);
                drop(state);
                shared.news();
                state = shared.lock();
            }
            None if same => {
                reader = None;
                // The video has fewer frames than it said.
                if let Some(video) = state.videos.get_mut(file) {
                    video.end = Some(from);
                    if from == 0 {
                        video.failed = Some(format!("{} could not be read", path.display()));
                    }
                }
                drop(state);
                shared.news();
                state = shared.lock();
            }
            _ => reader = None,
        }
    }
}
