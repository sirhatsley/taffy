//! The graph compiler described in `COMPILER.md`.
//!
//! [`Compiler::compile`] turns one frame of a scene into a list of layers and
//! the data they use. [`Compiler::shader`] is the WGSL that draws them. The
//! shader changes only when a new chain of nodes appears.

mod about;
mod affine;
mod area;
mod builtin;
pub mod color;
mod compile;
mod drawing;
mod drawon;
mod effects;
mod geometry;
mod graph;
mod hold;
pub mod lipsync;
mod media;
mod moving;
mod pictures;
mod grid;
pub mod icons;
pub mod ink;
pub mod kernel;
pub mod node;
mod path;
mod pegs;
pub mod pickers;
pub mod shape;
mod shader;
mod tiles;
pub mod tips;
mod values;

pub use area::Area;
pub use color::{ColorPicker, Image, Images, PickerInput, Swatches, Widget};
pub use compile::{Compiler, Frame, Ghost, GpuLayer, GpuShape, Onion, Pictures, Route, Use};
pub use geometry::Geometry;
pub use media::{Clip, Found, Media, MediaFile, MediaIs, MediaKind, Picture, Saved, Want, not_found};
pub use node::{Marks, 
    Done, Job,
    Action, Changes, Control, Data, Drag, Eval, Field, FieldInput, FieldKind, Gesture, Given, GpuType, GpuValue, Handle, Icon, Input,
    Line, Look, MapResult, NodeType, Overlay, PegValue, Pointer, Preview, Registry, Resize, Role, Section, Setting, Shown, Socket, Style, Tool, ToolPreset, Transformation, ValueType, ViewOption, read_preset,
};
