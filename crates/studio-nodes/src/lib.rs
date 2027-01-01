//! The nodes that come with the program. They only see `studio-api`, like the nodes
//! of a plugin.

mod builtin;
mod drawing;
mod drawon;
mod effects;
mod hold;
pub mod lipsync;
mod moving;
mod path;
mod pegs;
pub mod pickers;
mod pictures;
mod values;

pub use builtin::all;
