//! The graph compiler described in `COMPILER.md`.
//!
//! [`Compiler::compile`] turns one frame of a scene into a list of layers and
//! the data they use. [`Compiler::shader`] is the WGSL that draws them. The
//! shader changes only when a new chain of nodes appears.

mod compile;
mod geometry;
mod graph;
pub mod kernel;
mod registry;
mod shader;
mod tiles;

pub use compile::{Compiler, Frame, Ghost, GpuLayer, GpuShape, Onion, Pictures, Route, Use};
pub use geometry::Geometry;
pub use registry::{NodeKind, Registry};
// What programs need to use the compiler.
pub use studio_api::*;
pub use studio_nodes::{lipsync, pickers};
