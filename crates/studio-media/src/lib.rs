//! Pictures and videos from files, for the nodes that show them.
//!
//! [`Library`] reads files in the background and keeps the ones used lately.
//! [`import`] copies files into a project. Videos are read by the ffmpeg program.

mod ffmpeg;
mod import;
mod library;
mod picture;

pub use ffmpeg::{command, find_ffmpeg, probe};
pub use import::{classify, import, keep, numbered};
pub use library::Library;
pub use picture::read_picture;

/// The kinds of picture files that can be read.
pub const PICTURES: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "tga"];
/// Video files to choose from. ffmpeg can read others too.
pub const VIDEOS: &[&str] = &["mp4", "mov", "m4v", "webm", "mkv", "avi", "mpg", "mpeg", "wmv", "flv", "ogv"];
