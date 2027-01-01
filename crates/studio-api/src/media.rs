//! Pictures and videos from files, as nodes see them. The program finds and reads
//! the files, so this only says what is needed.

use crate::color::Image;
use std::sync::{Arc, LazyLock};
use studio_model::json::{Object, Value};

/// Something to show. Files are named as in `studio_model::files`.
#[derive(Clone, Copy, Debug)]
pub enum Want<'a> {
    File(&'a str),
    /// One of a series of files in a folder. The ones after it come next.
    Series { folder: &'a str, files: &'a [&'a str], index: usize },
    /// A frame of a video, counted from 0.
    Video { file: &'a str, clip: Clip, index: u32 },
}

/// What is known about a video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clip {
    pub frames: u32,
    /// Frames per second as a fraction.
    pub rate: [u32; 2],
    /// In pixels.
    pub size: [u32; 2],
}

#[derive(Clone, Debug)]
pub enum Found {
    Ready(Arc<Image>),
    /// It is being read. Until then, something close to it can show.
    Waiting(Option<Arc<Image>>),
    /// Why there is nothing, for the user.
    Missing(String),
}

/// Where a compiler gets pictures from. An editor shouldn't wait for files here.
pub trait Media: Send + Sync {
    fn picture(&self, want: &Want) -> Found;
}

/// A picture for a shader, or none.
#[derive(Clone, Debug, Default)]
pub struct Picture {
    pub image: Option<Arc<Image>>,
    /// What is wrong with it. The program shows this to the user.
    pub problem: Option<String>,
}

impl Picture {
    pub fn size(&self) -> Option<[f32; 2]> {
        self.image.as_ref().map(|i| i.size.map(|n| n as f32))
    }
}

/// Shows instead of files that can't be found.
pub fn not_found() -> &'static Arc<Image> {
    static IMAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
        let image = Image::read_png("not found", include_bytes!("../assets/not-found.png"));
        Arc::new(image.expect("the pictures in assets are valid"))
    });
    &IMAGE
}

/// The kinds of files that a node can ask the user for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Picture,
    /// Pictures that follow each other, such as `run-001.png` and so on.
    Series,
    Video,
}

/// A file that the user picked. Unless the user wants otherwise, it was copied
/// into the project.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaFile {
    /// What to call it.
    pub name: String,
    pub what: MediaIs,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediaIs {
    Picture { file: String },
    /// The names of the files don't have the folder.
    Series { folder: String, files: Vec<String> },
    Video { file: String, clip: Clip },
}

fn find<'a>(object: &'a Object, name: &str) -> Option<&'a Value> {
    object.iter().find(|(key, _)| key == name).map(|(_, v)| v)
}

/// Files that a node has saved. This borrows, since a series can be long.
#[derive(Clone, Debug, PartialEq)]
pub enum Saved<'a> {
    Series { folder: &'a str, files: Vec<&'a str> },
    Video { file: &'a str, clip: Clip },
}

impl<'a> Saved<'a> {
    pub fn read(value: &'a Value) -> Option<Saved<'a>> {
        let Value::Object(saved) = value else { return None };
        let text = |name| find(saved, name)?.as_str().ok();
        if let Some(folder) = text("folder") {
            let files = find(saved, "files")?.as_array().ok()?.iter().filter_map(|f| f.as_str().ok()).collect::<Vec<_>>();
            return (!files.is_empty()).then_some(Saved::Series { folder, files });
        }
        let pair = |name| match find(saved, name)?.as_array().ok()? {
            [a, b] => Some([a.as_int().ok().filter(|n| *n > 0)?, b.as_int().ok().filter(|n| *n > 0)?]),
            _ => None,
        };
        let frames = find(saved, "frames")?.as_int::<u32>().ok()?.max(1);
        Some(Saved::Video { file: text("file")?, clip: Clip { frames, rate: pair("rate")?, size: pair("size")? } })
    }
}

impl MediaIs {
    /// For saving on a node. [`Saved::read`] reads it.
    pub fn write(&self) -> Value {
        let object = |all: Vec<(&str, Value)>| Value::Object(all.into_iter().map(|(name, v)| (name.to_string(), v)).collect());
        let pair = |p: [u32; 2]| Value::Array(p.iter().map(|n| Value::int((*n).into())).collect());
        match self {
            MediaIs::Picture { file } => object(vec![("file", Value::text(file))]),
            MediaIs::Series { folder, files } => object(vec![("folder", Value::text(folder)), ("files", Value::Array(files.iter().map(Value::text).collect()))]),
            MediaIs::Video { file, clip } => {
                object(vec![("file", Value::text(file)), ("frames", Value::int(clip.frames.into())), ("rate", pair(clip.rate)), ("size", pair(clip.size))])
            }
        }
    }
}
