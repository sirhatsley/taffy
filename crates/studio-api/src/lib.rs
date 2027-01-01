//! What a node is. Every node uses this, whether it comes with the program or with a
//! plugin. The nodes that come with the program are in a crate that can't reach
//! anything else, so that whatever they can do, a plugin can too.
//!
//! - [`node`]: the node type itself, and what it says and gets.
//! - [`simple`] and [`warp`]: most effects are one of these, and need little more than
//!   settings and a shader.
//! - [`color`], [`media`]: colors, and pictures from files.
//! - [`shape`], [`ink`], [`tips`]: drawings as the graphics card gets them.
//! - [`host`]: what a program hands over to run a node, or a test.

/// What a plugin can rely on. It goes up when something is added that older versions of
/// the program don't have, and those refuse a plugin that needs it.
pub const VERSION: u32 = 1;

pub mod affine;
mod area;
pub mod color;
mod grid;
pub mod icons;
pub mod ink;
mod media;
pub mod node;
pub mod shape;
pub mod simple;
pub mod text;
pub mod tips;
pub mod warp;

/// For programs that run nodes, and for testing one.
pub mod host {
    pub use crate::node::{Ask, CelShapes, Host};
}

pub use area::Area;
pub use color::{ColorPicker, Image, Images, PickerInput, Pickers, Swatches, Widget};
pub use media::{Clip, Found, Media, MediaFile, MediaIs, MediaKind, Picture, Saved, Want, not_found};
pub use node::{
    Action, Changes, Control, Data, Description, Done, Drag, Eval, Field, FieldInput, FieldKind, Follow, Gesture, Given, GpuType, GpuValue, Goes, Handle, Icon, Input,
    Interact, Job, Line, Look, MapResult, Marks, Matters, NodeType, Overlay, PegValue, Pointer, Preview, Resize, Role, Section, Setting, Shown, Socket, Style, Tool,
    ToolPreset, Transformation, Upgrade, UpgradeStep, ValueType, ViewOption, read_preset,
};
