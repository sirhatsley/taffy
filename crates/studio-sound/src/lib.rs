//! Reads sound files, and mixes the ones on a timeline. Everything is stereo, at
//! [`RATE`] samples per second. It doesn't play anything itself.

mod file;
pub mod rhubarb;
mod track;

pub use file::{Audio, PEAK, write_wav};
pub use track::{Track, frame_at, length_in_frames, sample_at};

/// Samples per second.
pub const RATE: u32 = 48_000;
