//! The project data model described in `DATA_MODEL.md`.
//!
//! * [`Scene`] is an immutable-by-convention snapshot: cloning is cheap and
//!   unchanged records are shared.
//! * All changes go through [`Editor::apply`], which checks them and records undo.
//! * [`commands`] builds the transactions behind common animator actions.
//! * [`store`] reads and writes project folders.

mod catalog;
pub mod commands;
mod edit;
pub mod expression;
pub mod files;
mod id;
mod keys;
pub mod json;
pub mod order;
mod preset;
mod project;
mod record;
mod scene;
pub mod store;
mod tag;
mod upgrade;
mod validate;

pub use catalog::{CORE, Catalog, Goes, NodeInfo, ValueType, is_plugin_id, plugin_of};
pub use edit::{Edit, Editor, Rejected, Transaction};
pub use id::Id;
pub use expression::Expression;
pub use keys::{Ease, Key, Side, When, handles, list_at, read_list, value_at, write_list};
pub use preset::{Preset, Presets};
pub use project::{ColorModel, ColorModels, NamedColor, Project, sorted_models};
pub use record::*;
pub use scene::{Active, Effect, Marker, Note, Scene, SceneInfo};
pub use tag::Tag;
pub use upgrade::{Step, Upgrade, upgrade};
pub use validate::Problem;
